//! Authorizers other than policies, and asking whether actions are allowed.

use ash::Subject;
use ash::authorizer::*;
use ash::can::CanOutcome;
use ash::opts::BulkTransaction;
use ash::policy::PolicyAuthorizer;
use ash::prelude::*;
use ash::resource::{ActionType, BulkStrategy};
use std::cell::RefCell;
use std::sync::Arc;

#[track_caller]
fn assert_forbidden<T: std::fmt::Debug>(result: Result<T>) -> AshError {
    let error = result.unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");
    error
}

// ------------------------------------------------------------------------- A scripted authorizer

#[derive(Clone, Default)]
enum Answer {
    #[default]
    Authorized,
    Forbidden,
    Filter(Expr),
    /// Decides once there is data.
    Continue,
}
thread_local! {
    static ANSWER: RefCell<Answer> = RefCell::default();
    /// The titles of the records that pass [`Answer::Continue`].
    static ALLOWED: RefCell<Vec<&'static str>> = const { RefCell::new(vec![]) };
}
fn answer(answer: Answer) {
    ANSWER.set(answer);
}

struct Scripted;
impl Authorizer for Scripted {
    fn name(&self) -> Atom {
        atom!("Scripted")
    }
    fn initial_state(
        &self,
        actor: &Value,
        _: Resource,
        _: &Arc<Action>,
        _: Option<ash::Domain>,
    ) -> AuthorizerState {
        Arc::new(actor.clone())
    }
    fn strict_check(&self, state: AuthorizerState, _: &AuthorizerContext) -> StrictCheckResult {
        match ANSWER.with_borrow(Clone::clone) {
            Answer::Authorized => StrictCheckResult::Authorized(state),
            Answer::Forbidden => StrictCheckResult::Error(forbidden_error(vec![])),
            Answer::Filter(filter) => StrictCheckResult::Filter(filter, state),
            Answer::Continue => StrictCheckResult::Continue(state),
        }
    }
    fn check(&self, _: &AuthorizerState, context: &AuthorizerContext) -> CheckResult {
        let titles = ALLOWED.with_borrow(Clone::clone);
        let allowed =
            |record: &Record| titles.iter().any(|title| record["title"] == (*title).into());
        let records = context.data.clone().unwrap_or_default();
        CheckResult::Data(records.into_iter().filter(allowed).collect())
    }
}

domain! {
    pub Domain;
    resources {
        resource Post
        resource Article
        resource Topic
        resource Comment
        resource Vault
        resource Gauge
    }
}
domain! {
    pub RequiringActor;
    authorization { require_actor? true }
    resources { resource Note }
}
resource! {
    pub Post, domain: Domain, data_layer: Ets, authorizers: [Scripted];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :title_is_authorization {
            accept []
            change |changeset, context| {
                changeset.change_attribute("title", Value::from(context.authorize).to_string())
            }
        }
        action :ping, :atom { run |_input, _context| Ok(Atom::new("pong")) }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
    }
}
resource! {
    pub Note, domain: RequiringActor, data_layer: Ets, authorizers: [Scripted];
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
}
fn post(title: &str) -> Record {
    ash::create_input(Post, map! { title: title }, opts! { authorize: false }).unwrap()
}
fn titles() -> Vec<String> {
    let posts = ash::read(Query::from(Post).sort("title"), opts! { authorize: true }).unwrap();
    posts.into_iter().map(|post| post["title"].to_string()).collect()
}

#[test]
fn authorizers_are_asked() {
    answer(Answer::Forbidden);
    assert_forbidden(ash::create_input(Post, map! { title: "test" }, ()));
    answer(Answer::Authorized);
    let opts = opts! { actor: "an actor", action: "title_is_authorization" };
    assert_eq!(ash::create_input(Post, map! {}, opts).unwrap()["title"], "true".into());
}

#[test]
fn actors_can_be_required() {
    let create = |built: Opts, called: Opts| {
        ash::create(Changeset::for_create(Note, "create", map! { title: "test" }, built), called)
    };
    let nobody = || opts! { actor: Value::Nil };
    answer(Answer::Forbidden);
    assert_forbidden(create(nobody(), Opts::new()));
    answer(Answer::Authorized);
    for called in [Opts::new(), nobody()] {
        let error = assert_forbidden(create(Opts::new(), called));
        assert!(error.has_kind(ErrorKind::DomainRequiresActor), "{error}");
    }
    create(nobody(), Opts::new()).unwrap();
}

#[test]
fn filters() {
    let (bad, good) = (post("test"), post("foo"));
    answer(Answer::Filter(expr!(title == "foo")));
    assert_eq!(titles(), ["foo"]);

    // There is nothing to filter when creating.
    let created = ash::create_input(Post, map! { title: "test" }, opts! { authorize: true });
    assert_forbidden(created);
    // The filter applies to the data before the update.
    let update =
        |post: &Record| ash::update_input(post, map! { title: "next" }, opts! { authorize: true });
    assert_forbidden(update(&bad));
    let next = update(&good).unwrap();
    assert_forbidden(update(&next));

    let error = ash::run_action(ActionInput::for_action(Post, "ping", map! {}, ()), ());
    let error = error.unwrap_err().to_string();
    let expected = "Cannot use filter checks with generic actions";
    assert!(error.contains(expected), "{error}");
}

#[test]
fn records_that_are_checked() {
    let (bad, good) = (post("test"), post("foo"));
    answer(Answer::Continue);
    ALLOWED.set(vec!["foo", "next"]);
    assert_eq!(titles(), ["foo"]);
    let update =
        |post: &Record| ash::update_input(post, map! { title: "next" }, opts! { authorize: true });
    assert_forbidden(update(&bad));
    update(&good).unwrap();
    assert_eq!(titles(), ["next"]);
}

// --------------------------------------------------------------------------- Several authorizers

/// Hides the records for which an attribute is set.
struct Without(&'static str);
impl Authorizer for Without {
    fn name(&self) -> Atom {
        Atom::new(self.0)
    }
    fn initial_state(
        &self,
        _: &Value,
        _: Resource,
        _: &Arc<Action>,
        _: Option<ash::Domain>,
    ) -> AuthorizerState {
        Arc::new(())
    }
    fn strict_check(&self, state: AuthorizerState, _: &AuthorizerContext) -> StrictCheckResult {
        StrictCheckResult::Authorized(state)
    }
    fn check(&self, _: &AuthorizerState, _: &AuthorizerContext) -> CheckResult {
        CheckResult::Authorized
    }
    fn alter_filter(
        &self,
        filter: Option<Filter>,
        _: &AuthorizerState,
        _: &AuthorizerContext,
    ) -> Result<Option<Filter>> {
        let addition = expr!(^ref(self.0) == false);
        let expression = match filter.and_then(|filter| filter.expression) {
            Some(expression) => expr!(^expression and ^addition),
            None => addition,
        };
        Filter::parse(Article.into(), expression).map(Some)
    }
}

resource! {
    pub Article, domain: Domain, data_layer: Ets,
        authorizers: [Without("archived"), Without("hidden")];
    ets { private? true }
    actions { defaults [:read, create: [:body, :archived, :hidden], update: [:body]] }
    attributes {
        uuid_primary_key :id
        attribute :body, :string, public?: true
        attribute :archived, :boolean, default: false, public?: true
        attribute :hidden, :boolean, default: false, public?: true
    }
}

#[test]
fn every_authorizer_alters_the_query() {
    let article = |input: Map| ash::create_input(Article, input, opts! { authorize: false });
    let record = article(map! { body: "before" }).unwrap();
    article(map! { archived: true }).unwrap();
    article(map! { hidden: true }).unwrap();
    assert_eq!(ash::read(Article, ()).unwrap().len(), 1);
    assert_eq!(ash::count(Article, ()).unwrap(), 1);

    // Also the base query that a changeset is authorized against.
    let changeset = Changeset::for_update(&record, "update", map! { body: "after" }, ());
    let base = Query::from(Article).for_read("read", map! {}, ());
    let opts = opts! {
        alter_source: true,
        run_queries: false,
        base_query: base,
        maybe_is: false,
        return_forbidden_error: true,
    };
    let authorized =
        ash::can::authorize(changeset.into(), Domain::domain(), Value::Nil, opts).unwrap();
    let ash::can::Authorization::Yes(altered) = authorized else { panic!("{authorized:?}") };
    assert!(matches!(altered.subject, Some(Subject::Changeset(_))));
    let filter = format!("{:?}", altered.query.unwrap().filter);
    assert!(filter.contains("archived == false"), "{filter}");
    assert!(filter.contains("hidden == false"), "{filter}");
}

/// Forbids every action, without an error of its own.
struct Closed;
impl Authorizer for Closed {
    fn name(&self) -> Atom {
        atom!("Closed")
    }
    fn initial_state(
        &self,
        _: &Value,
        _: Resource,
        _: &Arc<Action>,
        _: Option<ash::Domain>,
    ) -> AuthorizerState {
        Arc::new(())
    }
    fn strict_check(&self, state: AuthorizerState, _: &AuthorizerContext) -> StrictCheckResult {
        StrictCheckResult::Continue(state)
    }
    fn check(&self, state: &AuthorizerState, _: &AuthorizerContext) -> CheckResult {
        CheckResult::Forbidden(state.clone())
    }
}
resource! {
    pub Vault, domain: Domain, data_layer: Ets, authorizers: [Closed];
    ets { private? true  transaction_group :can_vault }
    attributes { integer_primary_key :id, writable?: true, public?: true }
    actions { defaults [:read, :destroy, create: :*] }
}
#[test]
fn an_authorizer_does_not_need_an_error_of_its_own() {
    let vault = ash::seed::seed(Vault, map! { id: 1 }, ()).unwrap();
    assert_forbidden(ash::create_input(Vault, map! { id: 2 }, ()).map(drop));
    assert_forbidden(ash::destroy(&vault, ()));
    assert_forbidden(ash::read(Vault, ()).map(drop));
    let opts = opts! { return_errors: true };
    let result = ash::bulk_create(vec![map! { id: 2 }], Vault, "create", opts);
    assert_eq!(result.errors.unwrap()[0].class(), ErrorClass::Forbidden);
}

thread_local! {
    /// What [`Watching`] was asked for since the last time.
    static ASKED: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}
/// Looks at every record, and can not say anything about the first one.
struct Watching;
impl Authorizer for Watching {
    fn name(&self) -> Atom {
        atom!("Watching")
    }
    fn initial_state(
        &self,
        _: &Value,
        _: Resource,
        action: &Arc<Action>,
        _: Option<ash::Domain>,
    ) -> AuthorizerState {
        Arc::new(action.type_)
    }
    fn strict_check(&self, state: AuthorizerState, _: &AuthorizerContext) -> StrictCheckResult {
        match state.downcast_ref::<ActionType>() {
            Some(ActionType::Read) => StrictCheckResult::Authorized(state),
            _ => StrictCheckResult::Continue(state),
        }
    }
    fn check(&self, _: &AuthorizerState, context: &AuthorizerContext) -> CheckResult {
        ASKED.with_borrow_mut(|asked| asked.push("check".into()));
        let data = context.data.clone().unwrap_or_default();
        match data.iter().any(|record| record["id"] == 1.into()) {
            true => CheckResult::Error(AshError::from("nobody knows")),
            false => CheckResult::Authorized,
        }
    }
    fn add_calculations(
        &self,
        subject: Subject,
        state: AuthorizerState,
        _: &AuthorizerContext,
    ) -> Result<(Subject, AuthorizerState)> {
        if matches!(subject, Subject::Changeset(_)) {
            ASKED.with_borrow_mut(|asked| asked.push("add_calculations".into()));
        }
        Ok((subject, state))
    }
}
resource! {
    pub Gauge, domain: Domain, data_layer: Ets, authorizers: [Watching];
    ets { private? true  transaction_group :can_gauge }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :level, :integer, public?: true
    }
    actions { defaults [:read, update: :*] }
}
fn gauges() -> Vec<Record> {
    let gauge = |id: i64| ash::seed::seed(Gauge, map! { id: id, level: 0 }, ()).unwrap();
    [1, 2].map(gauge).into()
}

#[test]
fn a_check_that_fails_does_not_allow_anything() {
    let gauges = gauges();
    let ask = |gauge: &Record, opts: Opts| ash::can((gauge, "update"), Value::Nil, opts);
    assert_eq!(ask(&gauges[0], ().into()), Ok(false));
    assert_eq!(ask(&gauges[1], ().into()), Ok(true));
    let reason = opts! { return_forbidden_error: true };
    let outcome = ash::can_outcome((&gauges[0], "update"), Value::Nil, reason).unwrap();
    let CanOutcome::No(Some(error)) = outcome else { panic!("{outcome:?}") };
    assert!(error.to_string().contains("nobody knows"), "{error}");
}

#[test]
fn batches_are_checked_with_and_without_a_transaction() {
    let gauges = gauges();
    ASKED.take();
    ash::update_input(&gauges[1], map! { level: 1 }, ()).unwrap();
    assert_eq!(ASKED.take(), ["add_calculations", "check"]);
    for transaction in [BulkTransaction::None, BulkTransaction::Batch] {
        let opts = opts! {
            strategy: &[BulkStrategy::Stream],
            transaction: transaction,
            return_errors: true,
        };
        let input = map! { level: 2 };
        let result = ash::bulk_update(vec![gauges[1].clone()], "update", input, opts);
        assert_eq!(result.errors, Some(vec![]));
        assert_eq!(ASKED.take(), ["check"], "{transaction:?}");
    }
}

// ------------------------------------------------------------------------------------ Aggregates

resource! {
    pub Topic, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
        update :append_comment {
            require_atomic? false
            argument :comment, :map, allow_nil?: false
            change manage_relationship(:comment, :comments, type: :create)
        }
        update :update_if_no_comment {}
        update :update_if_no_comment_inline {}
        update :update_unless_invalid_comment {}
        update :update_unless_invalid_comment_inline {}
    }
    policies {
        policy action(:update_if_no_comment) {
            forbid_if expr(comment_count > 0)
            authorize_if always()
        }
        policy action(:update_if_no_comment_inline) {
            forbid_if expr(count(comments) > 0)
            authorize_if always()
        }
        policy action(:update_unless_invalid_comment) {
            forbid_if expr(has_invalid_comment)
            authorize_if always()
        }
        policy action(:update_unless_invalid_comment_inline) {
            forbid_if expr(exists(comments, content == "invalid"))
            authorize_if always()
        }
        policy always() { authorize_if always() }
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :content, :string, allow_nil?: false, public?: true
    }
    relationships { has_many :comments, Comment }
    aggregates {
        count :comment_count, :comments
        exists :has_invalid_comment, :comments { filter expr(content == "invalid") }
    }
}
resource! {
    pub Comment, domain: Domain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_v7_primary_key :id
        attribute :content, :string, allow_nil?: false, public?: true
    }
    relationships { belongs_to :topic, Topic }
}

#[test]
fn policies_can_use_aggregates() {
    let topic = ash::create_input(Topic, map! { content: "topic" }, ()).unwrap();
    let comment = |content: &str| {
        let input = map! { comment: map! { content: content } };
        ash::update_input(&topic, input, opts! { action: "append_comment" }).unwrap();
    };
    let assert_allowed = |if_no_comment: bool, unless_invalid: bool| {
        let topic = ash::get(Topic, topic.value("id"), ()).unwrap();
        for (action, expected) in [
            ("update_if_no_comment", if_no_comment),
            ("update_if_no_comment_inline", if_no_comment),
            ("update_unless_invalid_comment", unless_invalid),
            ("update_unless_invalid_comment_inline", unless_invalid),
        ] {
            assert_eq!(ash::can((&topic, action), (), ()).unwrap(), expected, "{action}");
        }
    };
    assert_allowed(true, true);
    comment("valid");
    assert_allowed(false, true);
    comment("invalid");
    assert_allowed(false, false);
}

// --------------------------------------------------------------------------------------- Options

#[test]
fn answers_that_depend_on_data() {
    let (bad, good) = (post("test"), post("foo"));
    let outcome = |opts: Opts| ash::can_outcome((Post, "read"), (), opts).unwrap().as_bool();
    answer(Answer::Continue);
    ALLOWED.set(vec!["foo"]);
    assert_eq!(outcome(Opts::new()), None);
    assert_eq!(outcome(opts! { maybe_is: true }), Some(true));
    assert_eq!(outcome(opts! { maybe_is: false }), Some(false));
    assert!(ash::can((Post, "read"), (), ()).unwrap());
    assert!(!ash::can((Post, "read"), (), opts! { maybe_is: false }).unwrap());

    let error = ash::can_outcome((Post, "read"), (), opts! { no_check: true }).unwrap_err();
    assert!(error.has_kind(ErrorKind::MustPassStrictCheck), "{error}");
    let custom = AshError::new(ErrorKind::Unavailable);
    let opts = opts! { no_check: true, on_must_pass_strict_check: custom };
    let error = ash::can_outcome((Post, "read"), (), opts).unwrap_err();
    assert!(error.has_kind(ErrorKind::Unavailable), "{error}");

    // Records of updates are looked up, unless no queries may run.
    let update =
        |post: &Record, opts: Opts| ash::can_outcome((post, "update"), (), opts).unwrap().as_bool();
    assert_eq!(update(&good, Opts::new()), Some(true));
    assert_eq!(update(&bad, Opts::new()), Some(false));
    assert_eq!(update(&bad, opts! { run_queries: false }), None);

    // A filter hides records, which is no reason to forbid the read.
    answer(Answer::Filter(expr!(title == "foo")));
    let data = |posts: &[&Record]| {
        let posts: Vec<Record> = posts.iter().copied().cloned().collect();
        opts! { data: posts }
    };
    assert_eq!(outcome(Opts::new()), Some(true));
    assert_eq!(outcome(data(&[&good])), Some(true));
    assert_eq!(outcome(data(&[&good, &bad])), Some(false));
    assert_eq!(outcome(data(&[])), Some(true));
}

#[test]
fn errors_instead_of_no() {
    answer(Answer::Forbidden);
    assert!(!ash::can((Post, "read"), (), ()).unwrap());
    let with_error = || opts! { return_forbidden_error: true };
    assert_forbidden(ash::can((Post, "read"), (), with_error()));
    let outcome = |opts: Opts| ash::can_outcome((Post, "read"), (), opts).unwrap();
    assert!(matches!(outcome(Opts::new()), CanOutcome::No(None)));
    assert!(matches!(outcome(with_error()), CanOutcome::No(Some(_))));
}

#[test]
fn altered_subjects() {
    let filter = |outcome| match outcome {
        CanOutcome::Yes(Some(subject)) => match *subject {
            Subject::Query(query) => format!("{:?}", query.filter),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let ask = |opts| ash::can_outcome((Article, "read"), (), opts).unwrap();
    let altered = filter(ask(opts! { alter_source: true }));
    assert!(altered.contains("archived == false"), "{altered}");
    assert!(matches!(ask(Opts::new()), CanOutcome::Yes(None)));

    answer(Answer::Filter(expr!(title == "foo")));
    let ask = |opts| ash::can_outcome((Post, "read"), (), opts).unwrap();
    let altered = filter(ask(opts! { alter_source: true }));
    assert!(altered.contains("title == \"foo\""), "{altered}");
}

#[test]
fn invalid_input() {
    answer(Answer::Authorized);
    let create =
        |opts: Opts| ash::can((Post, "create", map! { title: list![1] }), (), opts).unwrap();
    assert!(create(Opts::new()));
    assert!(!create(opts! { validate: true }));
    let opts = opts! { validate: true, return_forbidden_error: true };
    let error = ash::can((Post, "create"), (), opts).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid, "{error}");
}

#[test]
fn actions_that_do_not_exist() {
    let error = ash::can((Post, "missing"), (), ()).unwrap_err().to_string();
    assert!(error.contains("missing"), "{error}");
}
