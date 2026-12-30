//! Whether an action is authorized can be said in three places: the options of the call, the
//! options its query, changeset or input was built with, and the `authorize` setting of the
//! domain. Runs the combinations through every kind of action.
//!
//! Each resource holds a record that the policy for reads hides, one that the policies for writes
//! forbid, and one that neither applies to. Nothing may be created, and nobody may run the generic
//! action, so these succeed only when they are not authorized.

use super::*;
use ash::domain::AuthorizeWhen;
use ash::policy::PolicyAuthorizer;
use ash::resource::BulkStrategy;
use ash::seed;

macro_rules! post {
    ($post:ident, $domain:ident, $authorize:ident) => {
        domain! {
            pub $domain;
            authorization { authorize :$authorize }
            resources { resource $post }
        }
        resource! {
            pub $post, domain: $domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            attributes {
                uuid_primary_key :id
                attribute :name, :string, allow_nil?: false, public?: true
                attribute :text, :string, public?: true
                attribute :hidden, :boolean, allow_nil?: false, default: false, public?: true
                attribute :locked, :boolean, allow_nil?: false, default: false, public?: true
            }
            actions {
                default_accept [:text]
                defaults [:read, :destroy, update: [:text], create: [:name]]
                action :ping, :atom { run |_input, _context| Ok(Atom::new("pong")) }
            }
            policies {
                policy action_type(:read) { authorize_if expr(hidden == false) }
                policy action_type([:update, :destroy]) { authorize_if expr(locked == false) }
                policy action_type([:create, :action]) { authorize_if never() }
            }
        }
    };
}
post!(ByDefault, ByDefaultDomain, by_default);
post!(WhenRequested, WhenRequestedDomain, when_requested);
post!(Always, AlwaysDomain, always);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Operation {
    Read,
    Create,
    Update,
    Destroy,
    Action,
    BulkUpdate(BulkStrategy),
    BulkDestroy(BulkStrategy),
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Observed {
    Authorized,
    Unauthorized,
    /// The domain does not allow turning authorization off.
    Refused,
}
/// The actor, which can be `nil`, and `authorize`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct With(Option<bool>, Option<bool>);
impl With {
    fn opts(self) -> Opts {
        let actor = self.0.map(|some| if some { map! { id: "user" }.into() } else { Value::Nil });
        Opts { actor, authorize: self.1, ..Opts::new() }
    }
}
const NOTHING: With = With(None, None);

/// An option of the call comes first, then what the subject was built with, then the domain.
fn expected(mode: AuthorizeWhen, built: Option<With>, called: With) -> Observed {
    let built = built.unwrap_or(NOTHING);
    let with_actor = called.0.is_some() || built.0.is_some();
    let authorize = match (mode, called.1.or(built.1)) {
        (AuthorizeWhen::Always, Some(false)) => return Observed::Refused,
        (AuthorizeWhen::Always, _) => true,
        (_, Some(authorize)) => authorize,
        (AuthorizeWhen::ByDefault, None) => true,
        (AuthorizeWhen::WhenRequested, None) => with_actor,
    };
    if authorize { Observed::Authorized } else { Observed::Unauthorized }
}

fn seed_posts(resource: Resource) -> Record {
    let post = |name: &str, hidden: bool, locked: bool| {
        let input = map! { name: name, text: "original", hidden: hidden, locked: locked };
        seed::seed(resource, input, ()).unwrap()
    };
    post("free", false, false);
    post("hidden", true, false);
    post("locked", false, true)
}
fn names(records: impl IntoIterator<Item = Record>) -> Vec<String> {
    let mut names: Vec<String> = records.into_iter().map(|r| r["name"].to_string()).collect();
    names.sort();
    names
}
fn all(resource: Resource) -> Vec<Record> {
    let mut query = Query::new(resource);
    query.private.internal = true;
    ash::read(query, opts! { authorize: false }).unwrap().into_iter().collect()
}
fn changed(resource: Resource) -> Vec<String> {
    names(all(resource).into_iter().filter(|post| post["text"] == "changed".into()))
}
fn one_of(found: Vec<String>, authorized: &[&str], unauthorized: &[&str]) -> Observed {
    match found {
        found if found == authorized => Observed::Authorized,
        found if found == unauthorized => Observed::Unauthorized,
        found => panic!("found {found:?}"),
    }
}
/// Whether a write that the policies forbid happened.
fn written<T: std::fmt::Debug>(result: Result<T>, happened: bool) -> Result<Observed> {
    assert_eq!(result.is_ok(), happened, "{result:?}");
    match result {
        Ok(_) => Ok(Observed::Unauthorized),
        Err(error) if error.has_kind(ErrorKind::DomainRequiresAuthorization) => Err(error),
        Err(error) => {
            assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");
            Ok(Observed::Authorized)
        }
    }
}

fn run(
    resource: Resource,
    operation: Operation,
    built: Option<With>,
    called: Opts,
) -> Result<Observed> {
    let locked = seed_posts(resource);
    let query = || match built {
        None => Query::new(resource),
        Some(with) => Query::new(resource).for_read("read", map! {}, with.opts()),
    };
    // What the write policies forbid is an error when streaming, which does not stop the rest.
    let bulk_opts = |strategy| {
        let opts = called.clone().strategy(&[strategy]).stop_on_error(false).return_errors(true);
        opts.allow_stream_with(ash::opts::StreamStrategy::FullRead)
    };
    let refusal = |errors: Option<Vec<AshError>>| {
        let refused = |e: &AshError| e.has_kind(ErrorKind::DomainRequiresAuthorization);
        errors.unwrap_or_default().into_iter().find(refused).map_or(Ok(()), Err)
    };
    let (text, name) = (map! { text: "changed" }, map! { name: "created" });
    match operation {
        Operation::Read => {
            let records = ash::read(query(), called.clone())?;
            assert_eq!(ash::count(query(), called)?, records.len());
            Ok(one_of(names(records), &["free", "locked"], &["free", "hidden", "locked"]))
        }
        Operation::Create => {
            let result = match built {
                None => ash::create_input(resource, name, called),
                Some(with) => ash::create(
                    Changeset::for_create(resource, "create", name, with.opts()),
                    called,
                ),
            };
            written(result, all(resource).len() == 4)
        }
        Operation::Update => {
            let result = match built {
                None => ash::update_input(&locked, text, called),
                Some(with) => {
                    ash::update(Changeset::for_update(&locked, "update", text, with.opts()), called)
                }
            };
            written(result, changed(resource) == ["locked"])
        }
        Operation::Destroy => {
            let result = match built {
                None => ash::destroy(&locked, called),
                Some(with) => {
                    let input = map! {};
                    let changeset = Changeset::for_destroy(&locked, "destroy", input, with.opts());
                    ash::destroy(changeset, called)
                }
            };
            written(result, all(resource).len() == 2)
        }
        Operation::Action => {
            let opts = built.unwrap_or(NOTHING).opts();
            let result =
                ash::run_action(ActionInput::for_action(resource, "ping", map! {}, opts), called);
            let happened = result.is_ok();
            written(result, happened)
        }
        Operation::BulkUpdate(strategy) => {
            refusal(ash::bulk_update(query(), "update", text, bulk_opts(strategy)).errors)?;
            Ok(one_of(changed(resource), &["free"], &["free", "hidden", "locked"]))
        }
        Operation::BulkDestroy(strategy) => {
            refusal(ash::bulk_destroy(query(), "destroy", map! {}, bulk_opts(strategy)).errors)?;
            Ok(one_of(names(all(resource)), &["hidden", "locked"], &[]))
        }
    }
}

fn check(resource: Resource, mode: AuthorizeWhen, operation: Operation) {
    let (yes, no) = (Some(true), Some(false));
    // An actor is a request to authorize, also when it is `nil`.
    let called =
        [NOTHING, With(yes, None), With(no, None), With(None, yes), With(None, no), With(yes, no)];
    let built = [NOTHING, With(yes, None), With(None, yes), With(None, no), With(yes, no)];
    let unbuilt = called.map(|called| (None, called));
    // What is built is called with nothing more, or with the options it was built with.
    let built = built.into_iter().flat_map(|with| [(Some(with), NOTHING), (Some(with), with)]);
    // The input of a generic action is always built.
    let unbuilt = unbuilt.into_iter().filter(|_| operation != Operation::Action);
    for (built, called) in unbuilt.chain(built) {
        for post in all(resource) {
            let mut changeset = Changeset::for_destroy(&post, "destroy", map! {}, ());
            changeset.private.internal = true;
            ash::destroy(changeset, opts! { authorize: false }).unwrap();
        }
        let observed = match run(resource, operation, built, called.opts()) {
            Ok(observed) => observed,
            Err(error) => {
                assert!(error.has_kind(ErrorKind::DomainRequiresAuthorization), "{error}");
                Observed::Refused
            }
        };
        let expected = expected(mode, built, called);
        let context = format!("{resource:?}: {operation:?} built {built:?} called {called:?}");
        assert_eq!(observed, expected, "{context}");
    }
}

macro_rules! matrix {
    ($($name:ident: $operation:expr),* $(,)?) => {$(
        #[test]
        fn $name() {
            check(ByDefault.into(), AuthorizeWhen::ByDefault, $operation);
            check(WhenRequested.into(), AuthorizeWhen::WhenRequested, $operation);
            check(Always.into(), AuthorizeWhen::Always, $operation);
        }
    )*};
}
matrix! {
    reads: Operation::Read,
    creates: Operation::Create,
    updates: Operation::Update,
    destroys: Operation::Destroy,
    generic_actions: Operation::Action,
    atomic_bulk_updates: Operation::BulkUpdate(BulkStrategy::Atomic),
    streamed_bulk_updates: Operation::BulkUpdate(BulkStrategy::Stream),
    atomic_bulk_destroys: Operation::BulkDestroy(BulkStrategy::Atomic),
    streamed_bulk_destroys: Operation::BulkDestroy(BulkStrategy::Stream),
}

#[test]
fn scopes_say_whether_to_authorize() {
    struct Authorizing;
    impl ash::Scope for Authorizing {
        fn authorize(&self) -> Option<bool> {
            Some(true)
        }
    }
    seed_posts(WhenRequested.into());
    let records = ash::read(WhenRequested, opts! { scope: Authorizing }).unwrap();
    assert_eq!(names(records), ["free", "locked"]);
}

/// A bulk action that is given an actor is never left without authorization by its query.
#[test]
fn bulk_actions_with_an_actor() {
    seed_posts(ByDefault.into());
    let query = Query::from(ByDefault).for_read("read", map! {}, opts! { authorize: false });
    let opts = opts! { actor: map! { id: "user" } }.strategy(&[BulkStrategy::Atomic]);
    ash::bulk_update(query, "update", map! { text: "changed" }, opts);
    assert_eq!(changed(ByDefault.into()), ["free"]);
}
