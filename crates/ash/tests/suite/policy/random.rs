//! Random policies, compared with what they say when they are read one after the other.

use super::*;
use ash::data_layer::ets::Ets;
use ash::opts::StreamStrategy;
use ash::policy::checks::*;
use ash::policy::*;
use ash::resource::BulkStrategy;

domain! { pub Domain; resources { allow_unregistered? true } }

resource! {
    /// The policies are added by the test.
    pub Flags, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :policy_random }
    attributes {
        uuid_primary_key :id
        attribute :a, :boolean, allow_nil?: false, public?: true
        attribute :b, :boolean, allow_nil?: false, public?: true
        attribute :c, :boolean, allow_nil?: false, public?: true
        attribute :note, :string, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: [:note]] }
}

/// Repeats itself for the same seed.
struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % limit
    }
    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// Decided by looking at the records.
struct Sees(&'static str);
impl Check for Sees {
    fn opts(&self) -> Keyword {
        kw! { field: self.0 }
    }
    fn describe(&self) -> String {
        format!("sees {}", self.0)
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(CheckOutcome::Unknown)
    }
    fn check(&self, _: &Value, all: Vec<Record>, _: &Map, _: &PolicyState) -> Result<Vec<Record>> {
        Ok(all.into_iter().filter(|record| record[self.0].is_truthy()).collect())
    }
}

/// A check, and how to find out whether it passes.
#[derive(Clone, Copy, Debug)]
enum Fact {
    Fixed(bool),
    Actor(&'static str),
    Filter(&'static str),
    /// A filter that uses two attributes.
    Both(&'static str, &'static str),
    Runtime(&'static str),
}
impl Fact {
    fn random(random: &mut Random, runtime: bool) -> Fact {
        let field = random.pick(&["a", "b", "c"]);
        match random.below(if runtime { 9 } else { 8 }) {
            0 => Fact::Fixed(random.below(2) == 0),
            1 | 2 => Fact::Actor(random.pick(&["x", "y"])),
            3 => Fact::Both(field, random.pick(&["a", "b", "c"])),
            8 => Fact::Runtime(field),
            _ => Fact::Filter(field),
        }
    }
    fn check(self) -> CheckRef {
        match self {
            Fact::Fixed(true) => always(),
            Fact::Fixed(false) => never(),
            Fact::Actor(field) => actor_attribute_equals(field, true),
            Fact::Filter(field) => expression(expr!(^ref(field) == true)),
            Fact::Both(one, other) => expression(expr!(^ref(one) == true and ^ref(other) == true)),
            Fact::Runtime(field) => CheckRef::new(Sees(field)),
        }
    }
    fn passes(self, actor: &Map, record: &Map) -> bool {
        let is_set = |map: &Map, field: &str| map.get_name(field).is_some_and(Value::is_truthy);
        match self {
            Fact::Fixed(value) => value,
            Fact::Actor(field) => is_set(actor, field),
            Fact::Filter(field) | Fact::Runtime(field) => is_set(record, field),
            Fact::Both(one, other) => is_set(record, one) && is_set(record, other),
        }
    }
}
#[derive(Clone, Debug)]
struct Rule {
    bypass: bool,
    access_type: AccessType,
    condition: Vec<Fact>,
    checks: Vec<(Effect, Fact)>,
}
impl Rule {
    /// With `manual`, checks that look at the records are part of policies of both access types.
    fn random(random: &mut Random, manual: bool) -> Rule {
        let is_runtime = random.below(3) == 0;
        let access_type = if is_runtime { AccessType::Runtime } else { AccessType::Filter };
        let runtime = is_runtime || manual;
        let effects =
            [Effect::AuthorizeIf, Effect::ForbidIf, Effect::AuthorizeUnless, Effect::ForbidUnless];
        let conditions = random.below(3);
        let condition = (0..conditions).map(|_| Fact::random(random, runtime)).collect();
        let mut checks: Vec<(Effect, Fact)> = (0..1 + random.below(3))
            .map(|_| (random.pick(&effects), Fact::random(random, runtime)))
            .collect();
        // Otherwise it would not be a valid bypass, or never authorize anything.
        checks.push((random.pick(&[effects[0], effects[2]]), Fact::random(random, runtime)));
        Rule { bypass: random.below(4) == 0, access_type, condition, checks }
    }
    fn policy(&self) -> Policy {
        let condition = self.condition.iter().map(|fact| fact.check()).collect();
        let policy = if self.bypass { Policy::bypass(condition) } else { Policy::new(condition) };
        let policy = policy.access_type(self.access_type);
        self.checks
            .iter()
            .fold(policy, |policy, (effect, fact)| policy.check(*effect, fact.check()))
    }
    fn applies(&self, passes: &dyn Fn(Fact) -> bool) -> bool {
        self.condition.iter().all(|fact| passes(*fact))
    }
    fn authorizes(&self, passes: &dyn Fn(Fact) -> bool) -> bool {
        let decisions = self.checks.iter().map(|(effect, fact)| effect.decide(Some(passes(*fact))));
        let mut decided = decisions.filter(|decision| *decision != Decision::Unknown);
        decided.next() == Some(Decision::Authorized)
    }
}
/// All policies that apply have to pass, up to the first bypass that does. One has to apply.
fn allowed(rules: &[Rule], passes: &dyn Fn(Fact) -> bool) -> bool {
    let mut any_applies = false;
    for rule in rules.iter().filter(|rule| rule.applies(passes)) {
        match (rule.bypass, rule.authorizes(passes)) {
            (true, true) => return true,
            (false, false) => return false,
            (bypass, _) => any_applies |= !bypass,
        }
    }
    any_applies
}

/// Whether the policies allow a record, whatever the checks say that look at it.
fn always_allowed(rules: &[Rule], actor: &Map, record: &Map) -> bool {
    (0..8).all(|bits: u8| {
        let outcome = map! { a: bits & 1 > 0, b: bits & 2 > 0, c: bits & 4 > 0 };
        allowed(rules, &|fact| match fact {
            Fact::Runtime(_) => fact.passes(actor, &outcome),
            fact => fact.passes(actor, record),
        })
    })
}

/// What an action did with each record. An action that is forbidden altogether did nothing.
///
/// With `manual`, reads can miss some of the allowed records: a check that looks at records does not
/// find any on its own in a policy with `access_type :filter`.
fn check(case: usize, rules: &[Rule], actor: &Map, manual: bool) {
    let mut dsl = Flags::dsl();
    dsl.name = Atom::new(&format!("policy.random.Flags{case}"));
    let dsl = rules.iter().fold(dsl, |dsl, rule| dsl.add(rule.policy()));
    let resource = dsl.build().unwrap();
    let inputs: Vec<Map> =
        (0..8).map(|bits| map! { a: bits & 1 > 0, b: bits & 2 > 0, c: bits & 4 > 0 }).collect();
    let allowed: Vec<bool> =
        inputs.iter().map(|input| allowed(rules, &|fact| fact.passes(actor, input))).collect();
    let records: Vec<Record> = inputs.iter().map(|input| seed(resource, input.clone())).collect();
    let of = |found: &[Record]| -> Vec<bool> {
        records.iter().map(|record| found.iter().any(|r| r["id"] == record["id"])).collect()
    };
    let opts = || opts! { actor: actor.clone() };
    let is_forbidden = |error: &AshError| error.class() == ErrorClass::Forbidden;
    let context = |action: &str| format!("{action} by {actor:?} with {rules:#?}");
    let nothing = vec![false; records.len()];

    let read = match ash::read(resource, opts()) {
        Ok(found) => of(&found.into_records()),
        Err(error) if is_forbidden(&error) => nothing.clone(),
        Err(error) => panic!("{error}"),
    };
    if !manual {
        assert_eq!(read, allowed, "{}", context("read"));
    }
    for ((read, allowed), input) in read.iter().zip(&allowed).zip(&inputs) {
        assert!(*allowed || !read, "{input:?} {}", context("read"));
        let always = always_allowed(rules, actor, input);
        assert!(*read || !always, "{input:?} {}", context("read"));
    }
    let count_of = |found: &[bool]| found.iter().filter(|allowed| **allowed).count();
    for ((record, expected), read) in records.iter().zip(&allowed).zip(&read) {
        // Runtime checks of updates need a transaction.
        let can = |action: &str| {
            let ask = || ash::can_outcome((record, action), actor.clone(), ());
            ash::transact(&[resource], ask).unwrap().as_bool()
        };
        assert_eq!(can("read"), Some(*read), "{}", context("can read"));
        assert_eq!(can("update"), Some(*expected), "{}", context("can update"));
    }
    match ash::count(resource, opts()) {
        Ok(count) => {
            assert_eq!(count, count_of(&read), "{}", context("count"));
        }
        Err(error) => assert!(is_forbidden(&error), "{error}"),
    }

    let written = |result: Result<Record>| match result {
        Ok(_) => true,
        Err(error) if is_forbidden(&error) => false,
        Err(error) => panic!("{error}"),
    };
    let updated: Vec<bool> = records
        .iter()
        .map(|record| written(ash::update_input(record, map! { note: "one" }, opts())))
        .collect();
    assert_eq!(updated, allowed, "{}", context("update"));
    let all = || ash::read(resource, opts! { authorize: false }).unwrap().into_records();
    let with_note = |note: &str| {
        let found: Vec<Record> = all().into_iter().filter(|r| r["note"] == note.into()).collect();
        of(&found)
    };
    assert_eq!(with_note("one"), allowed, "{}", context("update"));
    for (note, strategy) in [
        ("atomic", &[BulkStrategy::Atomic][..]),
        ("stream", &[BulkStrategy::Stream]),
        ("any", &[BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream]),
    ] {
        let opts = opts()
            .strategy(strategy)
            .allow_stream_with(StreamStrategy::FullRead)
            .stop_on_error(false)
            .return_errors(true);
        let result = ash::bulk_update(Query::new(resource), "update", map! { note: note }, opts);
        let errors = result.errors.unwrap_or_default();
        // What needs to look at records can not be decided for all of them at once.
        let not_atomic = |error: &AshError| error.has_kind(ErrorKind::NoMatchingBulkStrategy);
        assert!(errors.iter().all(|e| is_forbidden(e) || not_atomic(e)), "{errors:?}");
        let expected = if note != "stream" && !errors.is_empty() { &nothing } else { &read };
        assert_eq!(with_note(note), *expected, "{}", context(note));
    }

    let created: Vec<bool> = inputs
        .iter()
        .map(|input| written(ash::create_input(resource, input.clone(), opts())))
        .collect();
    assert_eq!(created, allowed, "{}", context("create"));
    assert_eq!(all().len(), records.len() + count_of(&allowed), "{}", context("create"));
}

#[test]
fn every_kind_of_action_agrees_with_the_policies() {
    let mut random = Random(0x9e3779b97f4a7c15);
    for case in 0..25 {
        let rules: Vec<Rule> =
            (0..1 + random.below(4)).map(|_| Rule::random(&mut random, false)).collect();
        let actor = map! { x: random.below(2) == 0, y: random.below(2) == 0 };
        check(case, &rules, &actor, false);
    }
}

#[test]
fn checks_that_look_at_records_are_never_ignored() {
    let mut random = Random(0x2545f4914f6cdd1d);
    for case in 0..40 {
        let rules: Vec<Rule> =
            (0..1 + random.below(3)).map(|_| Rule::random(&mut random, true)).collect();
        let actor = map! { x: random.below(2) == 0, y: random.below(2) == 0 };
        check(1000 + case, &rules, &actor, true);
    }
}
