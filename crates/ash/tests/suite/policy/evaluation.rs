//! Which checks run: only the ones that can have an influence on the result, and each of them once.

use super::*;
use ash::policy::*;
use std::cell::RefCell;

thread_local! {
    static EVALUATED: RefCell<Vec<&'static str>> = const { RefCell::new(vec![]) };
}

/// Remembers that it was evaluated.
struct Tracked {
    label: &'static str,
    result: bool,
}
impl SimpleCheck for Tracked {
    fn opts(&self) -> Keyword {
        kw! { label: self.label, result: self.result }
    }
    fn describe(&self) -> String {
        format!("tracked check {}", self.label)
    }
    fn matches(&self, _: &Value, _: &PolicyState) -> Result<bool> {
        EVALUATED.with_borrow_mut(|evaluated| evaluated.push(self.label));
        Ok(self.result)
    }
}
fn tracked(label: &'static str, result: bool) -> CheckRef {
    simple_check(Tracked { label, result })
}

domain! { pub Domain; resources { resource Post  resource Impossible } }

resource! {
    pub Post, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :visible { filter expr(title == "visible") }
    }
    policies {
        bypass action_type(:read) { authorize_if tracked("bypass", false) }
        policy action(:visible) { authorize_if expr(title == "visible") }
        policy action_type(:read) {
            forbid_if tracked("forbid read", false)
            authorize_if tracked("authorize read", true)
        }
        policy action_type(:create) { authorize_if tracked("create", false) }
        policy action_type([:update, :destroy]) { authorize_if tracked("write", true) }
    }
}
resource! {
    pub Impossible, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, :create] }
    policies {
        // `a and not a`, whatever the conditions say.
        policy [tracked("one", true), tracked("other", false)] { forbid_if always() }
    }
}

fn can(subject: impl Into<ash::can::Checkable>) -> (bool, Vec<&'static str>) {
    EVALUATED.take();
    let answer = ash::can(subject, (), ()).unwrap();
    let mut evaluated = EVALUATED.take();
    evaluated.sort();
    (answer, evaluated)
}

#[test]
fn every_check_that_matters_runs_once() {
    assert_eq!(can((Post, "read")), (true, vec!["authorize read", "bypass", "forbid read"]));
    assert_eq!(can((Post, "create", map! { title: "title" })), (false, vec!["create"]));
    let post = seed(Post, map! { title: "title" });
    assert_eq!(can((&post, "update", map! { title: "new" })), (true, vec!["write"]));
    assert_eq!(can((&post, "destroy")), (true, vec!["write"]));
}

#[test]
fn checks_without_an_influence_do_not_run() {
    assert_eq!(can((Impossible, "create")), (false, vec![]));
}

#[test]
fn filters_remain_next_to_decided_checks() {
    for title in ["visible", "hidden"] {
        seed(Post, map! { title: title });
    }
    let posts = ash::read(Post, opts! { action: "visible", actor: Value::Nil }).unwrap();
    let titles: Vec<Value> = posts.into_iter().map(|post| post.value("title")).collect();
    assert_eq!(titles, ["visible".into()]);
}
