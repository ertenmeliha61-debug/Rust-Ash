//! Policies as formulas, without running actions.

use ash::policy::checks::*;
use ash::policy::formula::Solution;
use ash::policy::*;
use ash::prelude::*;
use ash::resource::{Attribute, ResourceDsl};
use ash_sat::Expression;
use std::sync::{Arc, LazyLock};

static RESOURCE: LazyLock<Resource> = LazyLock::new(|| {
    ResourceDsl::new("policy.solving.Resource")
        .add(Attribute::uuid_primary_key("id"))
        .add(Action::read("read").tap(|a| a.primary = true))
        .add(Action::create("create"))
        .add(Action::update("hidden").tap(|a| a.public = false))
        .build()
        .unwrap()
});

fn state(action: &str, actor: impl Into<Value>, policies: Vec<Policy>) -> PolicyState {
    let action = RESOURCE.action(action).unwrap().clone();
    let set = PolicySet::new(policies, *RESOURCE, Some(&action));
    PolicyState::new(actor.into(), *RESOURCE, action, None).with_policies(set)
}
fn solve(actor: impl Into<Value>, policies: Vec<Policy>) -> Solution {
    state("read", actor, policies).solve().unwrap()
}
fn actor() -> Value {
    Value::from(map! { role: atom!("owner") })
}
fn nobody() -> Value {
    Value::Nil
}

/// Only decided by looking at records.
#[derive(Default)]
struct RuntimeCheck {
    config: Option<&'static str>,
}
impl Check for RuntimeCheck {
    fn name(&self) -> Atom {
        atom!("RuntimeCheck")
    }
    fn opts(&self) -> Keyword {
        kw! { config: self.config }
    }
    fn describe(&self) -> String {
        "returns true at runtime".into()
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(CheckOutcome::Unknown)
    }
}
fn runtime() -> CheckRef {
    CheckRef::new(RuntimeCheck::default())
}
fn runtime_with(config: &'static str) -> CheckRef {
    CheckRef::new(RuntimeCheck { config: Some(config) })
}

#[test]
fn formulas() {
    let policies = vec![Policy::new(vec![runtime()]).authorize_if(always())];
    let set = PolicySet::new(policies, *RESOURCE, None);
    assert_eq!(*set.expression(), Expression::Variable(runtime()));

    // Everything that depends on the action is decided for an action.
    let policies = || {
        vec![
            Policy::new(vec![action_type(vec!["read".into()])]).authorize_if(runtime()),
            Policy::new(vec![action(vec!["create".into()])]).authorize_if(always()),
            Policy::new(vec![private_action()]).authorize_if(never()),
        ]
    };
    let expression = |name: &str| {
        let action = RESOURCE.action(name).unwrap();
        PolicySet::new(policies(), *RESOURCE, Some(action)).expression().clone()
    };
    assert_eq!(expression("read"), Expression::Variable(runtime()));
    assert_eq!(expression("create"), Expression::Const(true));
    assert_eq!(expression("hidden"), Expression::Const(false));

    // Checks for several actions become alternatives.
    let set = PolicySet::new(
        vec![
            Policy::new(vec![action(vec!["read".into(), "create".into()])]).authorize_if(always()),
        ],
        *RESOURCE,
        None,
    );
    let one = |name: &str| Expression::Variable(action(vec![name.into()]));
    assert_eq!(*set.expression(), one("read").or(one("create")));
}

#[test]
fn bypass_with_a_condition_that_is_always_true() {
    let set = PolicySet::new(
        vec![
            Policy::bypass(vec![always()]).authorize_if(never()),
            Policy::new(vec![never()]).authorize_if(always()),
        ],
        *RESOURCE,
        None,
    );
    assert_eq!(*set.expression(), Expression::Const(false));
}

#[test]
fn decided_policies() {
    let present = || vec![actor_present()];
    let always_applies = || vec![always()];
    let cases: Vec<(&str, Vec<Policy>, bool, bool)> = vec![
        ("one", vec![Policy::new(present()).authorize_if(always())], true, false),
        ("empty", vec![], false, false),
        (
            "two that apply",
            vec![
                Policy::new(present()).authorize_if(always()),
                Policy::new(present()).authorize_if(always()),
            ],
            true,
            false,
        ),
        (
            "authorize_if that does not match",
            vec![Policy::new(vec![]).authorize_if(never())],
            false,
            false,
        ),
        (
            "one of two applies",
            vec![
                Policy::new(present()).authorize_if(always()),
                Policy::new(vec![never()]).authorize_if(always()),
            ],
            true,
            false,
        ),
        ("bypass", vec![Policy::bypass(present()).authorize_if(always())], true, false),
        (
            "bypass that fails after a policy that passes",
            vec![
                Policy::new(always_applies()).authorize_if(always()),
                Policy::bypass(always_applies()).authorize_if(never()),
            ],
            true,
            true,
        ),
        (
            "bypass before a policy that fails",
            vec![
                Policy::bypass(present()).authorize_if(always()),
                Policy::new(always_applies()).authorize_if(never()),
            ],
            true,
            false,
        ),
        (
            "bypass before a policy that passes",
            vec![
                Policy::bypass(present()).authorize_if(always()),
                Policy::new(always_applies()).authorize_if(always()),
            ],
            true,
            true,
        ),
        (
            "bypass after a policy that fails",
            vec![
                Policy::new(always_applies()).authorize_if(never()),
                Policy::bypass(present()).authorize_if(always()),
            ],
            false,
            false,
        ),
        (
            "two bypasses",
            vec![
                Policy::bypass(present()).authorize_if(always()),
                Policy::bypass(always_applies()).authorize_if(never()),
            ],
            true,
            false,
        ),
        (
            "contradicting conditions",
            vec![Policy::new(vec![actor_present(), never()]).authorize_if(always())],
            false,
            false,
        ),
        ("forbid_if", vec![Policy::new(vec![]).forbid_if(always())], false, false),
        (
            "forbid_if that does not match",
            vec![Policy::new(vec![]).forbid_if(never())],
            false,
            false,
        ),
        ("authorize_unless", vec![Policy::new(vec![]).authorize_unless(always())], false, false),
        (
            "authorize_unless that does not match",
            vec![Policy::new(vec![]).authorize_unless(never())],
            true,
            true,
        ),
        ("forbid_unless", vec![Policy::new(vec![]).forbid_unless(always())], false, false),
        (
            "forbid_unless that does not match",
            vec![Policy::new(vec![]).forbid_unless(never())],
            false,
            false,
        ),
        (
            "bypass that can only forbid",
            vec![
                Policy::bypass(vec![]).forbid_unless(always()),
                Policy::new(vec![]).authorize_if(never()),
            ],
            false,
            false,
        ),
        (
            "bypass that does not even forbid",
            vec![
                Policy::bypass(vec![]).forbid_if(never()),
                Policy::new(vec![]).authorize_if(never()),
            ],
            false,
            false,
        ),
        (
            "the first check decides",
            vec![Policy::new(vec![]).authorize_if(always()).forbid_if(always())],
            true,
            true,
        ),
        (
            "a check after one that authorizes, which would not decide",
            vec![Policy::new(vec![]).authorize_if(always()).forbid_if(never())],
            true,
            true,
        ),
        (
            "checks after one that does not decide",
            vec![Policy::new(vec![]).forbid_if(actor_absent()).authorize_if(always())],
            true,
            false,
        ),
    ];
    for (name, policies, with_actor, without_actor) in cases {
        assert_eq!(solve(actor(), policies.clone()), Solution::Decided(with_actor), "{name}");
        assert_eq!(solve(nobody(), policies), Solution::Decided(without_actor), "{name}");
    }
}

#[test]
fn only_checks_what_matters() {
    let admin = || actor_attribute_equals("role", atom!("admin"));
    for policies in [
        vec![Policy::new(vec![actor_present(), admin()]).authorize_if(always())],
        vec![Policy::new(vec![actor_present()]).authorize_if(admin())],
    ] {
        let mut state = state("read", nobody(), policies.clone());
        assert_eq!(state.solve().unwrap(), Solution::Decided(false));
        assert_eq!(state.facts.get(&actor_present()), Some(false));
        assert_eq!(state.facts.outcome(&admin()), None);

        let mut state = self::state("read", actor(), policies);
        assert_eq!(state.solve().unwrap(), Solution::Decided(false));
        assert_eq!(state.facts.get(&actor_present()), Some(true));
        assert_eq!(state.facts.get(&admin()), Some(false));
    }
    // `a and not a` is never true, so there is no need to look at `a`.
    let impossible = Policy::new(vec![admin(), actor_present()]).forbid_if(always());
    let mut state = state("read", actor(), vec![impossible]);
    assert_eq!(state.solve().unwrap(), Solution::Decided(false));
    assert!(state.facts.is_empty());
}

#[test]
fn scenarios_for_what_is_unknown() {
    let solution = solve(
        nobody(),
        vec![
            Policy::new(vec![runtime()]).authorize_if(always()),
            Policy::new(vec![runtime()]).authorize_if(always()),
            Policy::new(vec![runtime_with("b")]).authorize_if(always()),
        ],
    );
    assert_eq!(
        solution,
        Solution::Scenarios(vec![vec![(runtime(), true)], vec![(runtime_with("b"), true)]])
    );

    let solution = solve(
        nobody(),
        vec![
            Policy::new(vec![runtime()]).authorize_if(runtime_with("a")),
            Policy::new(vec![]).forbid_if(runtime_with("b")).authorize_if(always()),
        ],
    );
    let Solution::Scenarios(scenarios) = solution else { panic!("{solution:?}") };
    let expected = [
        vec![(runtime_with("a"), true), (runtime_with("b"), false)],
        vec![(runtime(), false), (runtime_with("b"), false)],
    ];
    assert_eq!(scenarios.len(), expected.len());
    assert!(expected.iter().all(|scenario| scenarios.contains(scenario)), "{scenarios:?}");
}

#[test]
fn errors_of_checks() {
    struct ErrorCheck;
    impl SimpleCheck for ErrorCheck {
        fn describe(&self) -> String {
            "always errors".into()
        }
        fn matches(&self, _: &Value, _: &PolicyState) -> Result<bool> {
            Err("something went wrong".into())
        }
    }
    let policy = Policy::new(vec![simple_check(ErrorCheck)]).authorize_if(always());
    let error = state("read", nobody(), vec![policy]).solve().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnknownError);
}

#[test]
fn facts() {
    let mut state = state("read", actor(), vec![]);
    assert_eq!(state.facts.outcome(&actor_present()), None);
    assert_eq!(state.decide(&actor_present()).unwrap(), Some(true));
    assert_eq!(state.facts.get(&actor_present()), Some(true));
    // Fixed results are not worth remembering.
    assert_eq!(state.decide(&always()).unwrap(), Some(true));
    assert_eq!(state.facts.len(), 1);
    assert_eq!(state.facts.get(&never()), Some(false));
    // What is known is not checked again, whatever the access type.
    state.facts.insert(&runtime(), Some(false));
    let strict = runtime().with_access_type(AccessType::Strict);
    assert_eq!(state.decide(&strict).unwrap(), Some(false));
    assert_eq!(state.decide(&runtime_with("a")).unwrap(), None);
    assert_eq!(state.facts.outcome(&runtime_with("a")), Some(None));
}

#[test]
fn debugging() {
    let expression = Expression::Variable(runtime())
        .and(Expression::Variable(runtime_with("a")).or(Expression::TRUE.not()));
    assert_eq!(
        ash::policy::formula::debug_expression(&expression, "Expr"),
        "Expr:\n\n\"returns true at runtime\" and (\"returns true at runtime\" or not true)"
    );
}

#[test]
fn responsible_policy() {
    let policies = vec![
        Policy::bypass(vec![]).authorize_if(never()).description("bypass"),
        Policy::new(vec![never()]).forbid_if(always()).description("does not apply"),
        Policy::new(vec![]).authorize_if(never()).description("undecided"),
        Policy::new(vec![]).authorize_if(always()).description("passes"),
        Policy::new(vec![]).forbid_if(always()).description("forbids"),
    ];
    let responsible = |policies: &[Policy]| {
        let set = PolicySet::new(policies.to_vec(), *RESOURCE, None);
        set.responsible_for_forbidden(&Facts::default())
            .map(|(policy, decision)| (policy.description.clone().unwrap(), decision))
    };
    assert_eq!(responsible(&policies), Some(("forbids".into(), Decision::Forbidden)));
    assert_eq!(responsible(&policies[..4]), Some(("undecided".into(), Decision::Unknown)));
    assert_eq!(responsible(&policies[..2]), None);
}

#[test]
fn definitions() {
    let problems = |entry: PolicyEntry| {
        let dsl = PoliciesDsl { entries: vec![entry], ..Default::default() };
        dsl.problems().into_iter().map(|(_, message)| message).collect::<Vec<_>>()
    };
    for policy in [Policy::new(vec![]), Policy::new(vec![never()]), Policy::bypass(vec![never()])] {
        assert_eq!(problems(policy.authorize_if(always()).into()), [""; 0]);
    }
    assert_eq!(problems(Policy::new(vec![]).into()), ["Policies must have at least one check."]);
    let bypass = Policy::bypass(vec![never()]).forbid_if(never());
    assert!(problems(bypass.into())[0].contains(
        "This policy only contains `forbid_if` or `forbid_unless` check types therefore"
    ));
    let group = |entries| PolicyGroup { condition: vec![], entries };
    assert_eq!(problems(group(vec![]).into()), ["Policy groups must contain at least one policy."]);
    assert_eq!(
        problems(group(vec![Policy::bypass(vec![]).authorize_if(always()).into()]).into()),
        ["Policy groups cannot contain bypass policies."]
    );
}

#[test]
fn resolving() {
    let inner = PolicyGroup {
        condition: vec![actor_present()],
        entries: vec![Policy::new(vec![runtime()]).authorize_if(always()).into()],
    };
    let dsl = PoliciesDsl {
        default_access_type: AccessType::Runtime,
        entries: vec![
            Policy::new(vec![]).authorize_if(runtime()).access_type(AccessType::Strict).into(),
            PolicyGroup {
                condition: vec![action_type(vec!["read".into()])],
                entries: vec![inner.into(), Policy::new(vec![]).authorize_if(runtime()).into()],
            }
            .into(),
        ],
        ..Default::default()
    };
    let policies = dsl.resolve();
    let conditions: Vec<Vec<String>> = policies
        .iter()
        .map(|policy| policy.condition.iter().map(|check| check.describe()).collect())
        .collect();
    assert_eq!(
        conditions,
        [
            vec!["always true"],
            vec!["action.type == :read", "actor is present", "returns true at runtime"],
            vec!["action.type == :read", "always true"],
        ]
    );
    let access: Vec<_> = policies.iter().map(|p| p.checks[0].check.access_type.unwrap()).collect();
    assert_eq!(access, [AccessType::Strict, AccessType::Runtime, AccessType::Runtime]);
}

/// Checks that know about each other.
#[test]
fn relations_between_checks() {
    #[derive(Clone)]
    struct Level(i128);
    impl Check for Level {
        fn opts(&self) -> Keyword {
            kw! { level: self.0 }
        }
        fn describe(&self) -> String {
            format!("level {}", self.0)
        }
        fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
            Ok(CheckOutcome::Unknown)
        }
        fn implies(&self, _: &CheckRef, other: &CheckRef, _: Resource) -> bool {
            other.downcast::<Level>().is_some_and(|other| other.0 <= self.0)
        }
        fn as_any(&self) -> Option<&dyn std::any::Any> {
            Some(self)
        }
    }
    let level = |level| CheckRef::new(Level(level));
    let solution = solve(
        nobody(),
        vec![Policy::new(vec![level(2)]).authorize_if(level(1)), {
            Policy::new(vec![]).authorize_if(level(3)).authorize_if(level(2))
        }],
    );
    // Level 3 implies level 2, and that implies level 1.
    assert_eq!(solution, Solution::Scenarios(vec![vec![(level(2), true)]]));
}

#[test]
fn check_keys() {
    let one: Vec<CheckRef> = vec![
        expression(expr!(title == "a")),
        relates_to_actor_via(vec!["owner".into()], kw! {}),
        changing_attributes(kw! { title: kw! { to: "a" } }),
        matches("same", |_, _| true),
    ];
    let other: Vec<CheckRef> = vec![
        expression(expr!(title == "b")),
        relates_to_actor_via(vec!["owner".into()], kw! { field: atom!("role") }),
        changing_attributes(kw! { title: kw! { from: "a" } }),
        matches("same", |_, _| true),
    ];
    for (one, other) in one.iter().zip(&other) {
        assert_eq!(one, &one.clone());
        assert_ne!(one, other);
        assert_eq!(one.key().name, other.key().name);
    }
    assert_eq!(expression(expr!(title == "a")), one[0]);
    let shared: Arc<dyn Check> = Arc::new(RuntimeCheck::default());
    assert_eq!(CheckRef::from_arc(shared), runtime());
}

#[test]
fn descriptions() {
    let names = |names: &[&str]| names.iter().map(|n| Atom::new(n)).collect::<Vec<_>>();
    let cases: Vec<(CheckRef, &str)> = vec![
        (always(), "always true"),
        (action(names(&["read"])), "action == :read"),
        (action(names(&["a", "b"])), "action in [:a, :b]"),
        (action_type(names(&["create", "read"])), "action.type in [:create, :read]"),
        (private_action(), "action is private (public?: false)"),
        (resource(vec![(*RESOURCE).into()]), "resource == policy.solving.Resource"),
        (actor_present(), "actor is present"),
        (actor_absent(), "actor is not present"),
        (actor_attribute_equals("role", atom!("admin")), "actor.role == :admin"),
        (context_equals(names(&["key"]), 1), "query_or_changeset.context[:key] == 1"),
        (context_equals(names(&["a", "b"]), "x"), "query_or_changeset[:a][:b] == \"x\""),
        (accessing_from(*RESOURCE, "posts"), "accessing from policy.solving.Resource.posts"),
        (selecting("title"), "selecting title"),
        (loading("title"), "loading title"),
        (changing_relationship("owner"), "changing relationship: owner"),
        (changing_relationships(names(&["a", "b"])), "changing any of a,b relationships"),
        (relating_to_actor("owner"), "relating this.owner to the actor"),
        (relates_to_actor_via(names(&["a", "b"]), kw! {}), "record.a.b == actor"),
        (can_read(names(&["post"]), kw! {}), "actor can read record.post"),
        (
            can_read(names(&["team", "organization"]), kw! { action: atom!("visible") }),
            "actor can read record.team.organization via :visible",
        ),
        (
            changing_attributes(kw! { a: kw! {}, b: kw! { from: 1, to: 2 } }),
            "changing a  and b from 1, to 2",
        ),
        (matches("the moon is full", |_, _| false), "the moon is full"),
    ];
    for (check, description) in cases {
        assert_eq!(check.describe(), description);
    }
}
