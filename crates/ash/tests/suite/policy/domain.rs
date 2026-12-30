//! Policies of a domain together with those of its resources.

use super::*;
use ash::policy::formula::Solution;
use ash::policy::*;
use ash_sat::Expression;
use std::cell::RefCell;
use std::collections::BTreeSet;

thread_local! {
    /// The permissions that were looked at.
    static EVALUATED: RefCell<Vec<&'static str>> = const { RefCell::new(vec![]) };
    /// The permissions whose checks were asked to rewrite themselves.
    static SIMPLIFIED: RefCell<BTreeSet<&'static str>> = const { RefCell::new(BTreeSet::new()) };
}

struct Permission(&'static str);
impl SimpleCheck for Permission {
    fn opts(&self) -> Keyword {
        kw! { permission: self.0 }
    }
    fn describe(&self) -> String {
        format!("permission {}", self.0)
    }
    fn matches(&self, actor: &Value, _: &PolicyState) -> Result<bool> {
        EVALUATED.with_borrow_mut(|evaluated| evaluated.push(self.0));
        Ok(actor.field(self.0).is_truthy())
    }
    fn simplify(&self, this: &CheckRef, _: Resource) -> Expression<CheckRef> {
        SIMPLIFIED.with_borrow_mut(|simplified| simplified.insert(self.0));
        Expression::Variable(this.clone())
    }
}
fn may(permission: &'static str) -> CheckRef {
    simple_check(Permission(permission))
}

domain! {
    pub Domain;
    resources { resource Post  resource Note }
    policies {
        bypass actor_attribute_equals(:admin?, true) { authorize_if always() }
        bypass action(:special) { authorize_if may("special_bypass") }
        policy private_action?() { authorize_if may("domain_private") }
        policy action_type(:read) { authorize_if may("domain_read") }
        policy action_type([:create, :update, :destroy]) { authorize_if may("domain_mutation") }
    }
}
resource! {
    pub Post, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :special {}
        read :internal, public?: false {}
    }
    policies {
        policy action_type(:read) { authorize_if may("resource_read") }
        policy action_type([:create, :update, :destroy]) { authorize_if may("resource_mutation") }
        policy action(:special) {
            forbid_unless may("resource_special")
            authorize_if always()
        }
    }
}
resource! {
    pub Note, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :secret, :string, public?: true
    }
    actions { defaults [:read] }
    policies { policy action_type(:read) { authorize_if may("resource_read") } }
    field_policies {
        field_policy :secret { authorize_if may("field_read") }
        field_policy :* { authorize_if always() }
    }
}
const PERMISSIONS: [&str; 7] = [
    "resource_read",
    "resource_mutation",
    "resource_special",
    "special_bypass",
    "domain_private",
    "domain_read",
    "domain_mutation",
];

fn state(action: &str, actor: impl Into<Value>) -> PolicyState {
    let resource = Resource::from(Post);
    let action = resource.action(action).unwrap().clone();
    PolicyState::new(actor.into(), resource, action, Some(Domain::domain()))
}
fn solve(action: &str, actor: impl Into<Value>) -> Solution {
    state(action, actor).solve().unwrap()
}
fn having(permissions: &[&str]) -> Map {
    permissions.iter().map(|name| (Value::Atom(Atom::new(name)), Value::Bool(true))).collect()
}

#[test]
fn decisions() {
    let without =
        |one: &&str| having(&PERMISSIONS.into_iter().filter(|p| p != one).collect::<Vec<_>>());
    let mut actors = vec![Value::Nil, map! {}.into(), having(&["admin?"]).into()];
    actors.push(having(&PERMISSIONS).into());
    actors.extend(PERMISSIONS.iter().map(|p| without(p).into()));
    actors.extend(PERMISSIONS.iter().map(|p| having(&[p]).into()));
    for actor in actors {
        let may = |permission: &str| actor.field(permission).is_truthy();
        let read = may("domain_read") && may("resource_read");
        let mutation = may("domain_mutation") && may("resource_mutation");
        for (action, allowed) in [
            ("read", read),
            ("special", may("special_bypass") || read && may("resource_special")),
            ("internal", read && may("domain_private")),
            ("create", mutation),
            ("update", mutation),
            ("destroy", mutation),
        ] {
            let expected = Solution::Decided(allowed || may("admin?"));
            assert_eq!(solve(action, actor.clone()), expected, "{action} by {actor:?}");
        }
    }
}

#[test]
fn checks_for_other_actions_are_not_evaluated() {
    // The same policies are asked again every time.
    for allowed in [true, false, true] {
        EVALUATED.take();
        let actor = map! { domain_read: allowed, resource_read: true };
        let mut state = state("read", actor);
        assert_eq!(state.solve().unwrap(), Solution::Decided(allowed));
        let evaluated = EVALUATED.take();
        assert!(evaluated.contains(&"domain_read"));
        assert!(evaluated.iter().all(|p| ["domain_read", "resource_read"].contains(p)));
        // What is known about the action can still be explained.
        for policy in state.policies.policies() {
            for condition in &policy.condition {
                let applies = match condition.describe().as_str() {
                    "action.type == :read" => true,
                    "action.type in [:create, :update, :destroy]" => false,
                    "action == :special" | "action is private" => false,
                    _ => continue,
                };
                assert_eq!(state.facts.get(condition), Some(applies), "{}", condition.describe());
            }
        }
    }
}

#[test]
fn checks_for_other_actions_are_not_simplified() {
    let simplified = |action: Option<&str>| {
        SIMPLIFIED.take();
        let resource = Post::resource();
        let action = action.map(|name| &**resource.action(name).unwrap());
        PolicySet::new(info::policies(Some(Domain::domain()), resource), resource, action);
        Vec::from_iter(SIMPLIFIED.take())
    };
    assert_eq!(simplified(Some("read")), ["domain_read", "resource_read"]);
    assert_eq!(simplified(Some("create")), ["domain_mutation", "resource_mutation"]);
    assert_eq!(simplified(None).len(), PERMISSIONS.len());
}

#[test]
fn policies_without_a_domain_or_an_action() {
    for allowed in [true, false] {
        let decided = Solution::Decided(allowed);
        let resource = Post::resource();
        let action = resource.action("read").unwrap().clone();
        let actor = map! { resource_read: allowed };
        let mut own = PolicyState::new(actor.into(), resource, action, None);
        assert_eq!(own.solve().unwrap(), decided);

        let set =
            |policies: Vec<Policy>, resource: Resource| PolicySet::new(policies, resource, None);
        let policy = Policy::new(vec![checks::always()]).authorize_if(may("without_action"));
        SIMPLIFIED.take();
        let without_action = set(vec![policy], resource);
        assert!(SIMPLIFIED.take().contains("without_action"));
        let state = state("read", map! { without_action: allowed });
        assert_eq!(state.with_policies(without_action).solve().unwrap(), decided);

        // Field policies are the same for all actions.
        let of_field = info::field_policies_for_field(Note.into(), "secret".into()).unwrap();
        let again = set(of_field.policies().to_vec(), Note.into());
        for policies in [(*of_field).clone(), again] {
            let state = self::state("read", map! { field_read: allowed });
            assert_eq!(state.with_policies(policies).solve().unwrap(), decided);
        }
    }
}

#[test]
fn actions() {
    let create =
        |actor: Map| ash::create_input(Post, map! { title: "foo" }, opts! { actor: actor });
    let count = |actor: Map| ash::read(Post, opts! { actor: actor }).map(|posts| posts.len());
    let reader = || having(&["domain_read", "resource_read"]);
    create(having(&["admin?"])).unwrap();
    assert_eq!(count(reader()).unwrap(), 1);
    assert_eq!(count(having(&["admin?"])).unwrap(), 1);
    assert_forbidden(count(having(&["resource_read"])));
    assert_forbidden(create(reader()));
    create(having(&["domain_mutation", "resource_mutation"])).unwrap();
}

#[test]
fn checks_that_conflict() {
    struct Flag(bool);
    impl Check for Flag {
        fn opts(&self) -> Keyword {
            kw! { expected: self.0 }
        }
        fn describe(&self) -> String {
            format!("runtime flag {}", self.0)
        }
        fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
            Ok(CheckOutcome::Unknown)
        }
        fn conflicts(&self, _: &CheckRef, other: &CheckRef, _: Resource) -> bool {
            other.downcast::<Flag>().is_some_and(|other| other.0 != self.0)
        }
        fn as_any(&self) -> Option<&dyn std::any::Any> {
            Some(self)
        }
    }
    let policy =
        |expected| Policy::new(vec![checks::always()]).authorize_if(CheckRef::new(Flag(expected)));
    let solve = |policies: Vec<Policy>| {
        let state = state("read", ());
        let set = PolicySet::new(policies, Post.into(), Some(&state.action));
        state.with_policies(set).solve().unwrap()
    };
    assert_eq!(solve(vec![policy(true), policy(false)]), Solution::Decided(false));
    assert!(matches!(solve(vec![policy(true), policy(true)]), Solution::Scenarios(_)));
}
