//! Reads with other configurations. The configuration belongs to the whole process, so these tests
//! have a binary of their own, and run one after the other.

use ash::config::{self, Config, LogLevel};
use ash::page::{Page, PageOpts, PageRequest, PageType, keyset};
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::sort::SortOrder;
use ash::types::{AsType, StorageType, TypeResult};
use ash::{BulkStatus, Keyword};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::ThreadId;

static CONFIGURED: Mutex<()> = Mutex::new(());

/// Changes the configuration until it is dropped.
struct Configured {
    before: Arc<Config>,
    _only_one: MutexGuard<'static, ()>,
}
impl Drop for Configured {
    fn drop(&mut self) {
        config::set((*self.before).clone());
    }
}
fn configure(change: impl FnOnce(&mut Config)) -> Configured {
    let guard = CONFIGURED.lock().unwrap_or_else(|error| error.into_inner());
    let before = config::get();
    config::update(change);
    Configured { before, _only_one: guard }
}
fn set_secret(secret: &str) {
    config::update(|config| config.keyset_signing_secret = Some(secret.into()));
}

/// Accepts anything, but does not say how to cast untrusted input.
struct Code;
impl Type for Code {
    fn name(&self) -> Atom {
        atom!("ReadConfig.Code")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::String
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}
impl AsType for Code {
    fn type_ref() -> TypeRef {
        TypeRef::new(&Code)
    }
}

domain! { pub ConfigDomain; resources { allow_unregistered? true } }
resource! {
    pub ConfigUser, domain: ConfigDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [create: :*, update: :*]
        read :read { primary? true  pagination keyset?: true, offset?: true, required?: false }
        read :keyset { pagination keyset?: true, required?: false }
        read :unpaginated
        read :too_late { prepare before_action(|query, _| query.load("posts")) }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :subname, :string, public?: true
        attribute :secret_name, :string, public?: true, sensitive?: true
        attribute :data, :term, public?: true
    }
    calculations { calculate :name_length, :integer, expr(string_length(name)), public?: true }
    relationships {
        has_many :posts, ConfigPost, destination_attribute: :user_id, public?: true
    }
}
resource! {
    pub ConfigPost, domain: ConfigDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    preparations { prepare build(load: [:title_length]) }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    calculations { calculate :title_length, :integer, expr(string_length(title)), public?: true }
    relationships { belongs_to :user, ConfigUser, public?: true }
}
resource! {
    pub ConfigCoded, domain: ConfigDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [create: [:code], update: [:count]]
        read :read { primary? true  pagination keyset?: true, required?: false }
    }
    attributes {
        attribute :code, Code, primary_key?: true, allow_nil?: false, public?: true
        attribute :count, :integer, public?: true
    }
}

resource! {
    /// Can be read by several threads at the same time.
    pub ConfigShared, domain: ConfigDomain, data_layer: Ets;
    actions {
        defaults [create: [:name]]
        read :read { primary? true  pagination offset?: true, countable: true, required?: false }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
resource! {
    /// Everybody only sees their own salary.
    pub ConfigEmployee, domain: ConfigDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        defaults [create: [:name, :salary]]
        read :read { primary? true  pagination keyset?: true, required?: false }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :salary, :integer, public?: true
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :salary { authorize_if expr(name == ^actor(:name)) }
        field_policy :* { authorize_if always() }
    }
}

fn users(names: &[&str]) {
    for name in names {
        let input = map! { name: *name, secret_name: format!("secret-{name}") };
        ash::create_input(ConfigUser::resource(), input, ()).unwrap();
    }
}
fn by(field: &str) -> Query {
    ConfigUser::query().sort([(field, SortOrder::Asc)])
}
fn limit(limit: usize) -> PageOpts {
    PageOpts::new().limit(limit)
}
fn read(query: Query, page: PageOpts) -> Result<Page> {
    let results = ash::read(query, opts! { action: "keyset", page: page })?;
    Ok(results.into_page().expect("a page"))
}
fn names(records: &[Record]) -> String {
    records.iter().map(|record| record["name"].to_string()).collect::<Vec<_>>().join(" ")
}
fn keyset_of(record: &Record) -> String {
    Page::keyset_of(record).expect("a keyset").to_owned()
}
#[track_caller]
fn assert_invalid_keyset<T: std::fmt::Debug>(result: Result<T>) -> String {
    let error = result.unwrap_err();
    assert!(error.has_kind(ErrorKind::InvalidKeyset), "{error}");
    let text = error.to_string();
    assert!(text.contains("Invalid value provided as a keyset"), "{text}");
    text
}

#[test]
fn keyset_pages_can_be_the_default() {
    let _guard = configure(|config| config.default_page_type = PageType::Keyset);
    users(&["a", "b"]);
    let page = |page: PageOpts| {
        let results = ash::read(by("name"), opts! { page: page }).unwrap();
        results.into_page().unwrap().type_
    };
    assert_eq!(page(limit(1)), PageType::Keyset);
    assert_eq!(page(limit(1).offset(0)), PageType::Offset);
}

#[test]
fn keysets_of_unpaginated_reads() {
    let guard = configure(|config| config.show_keysets_for_all_actions = false);
    users(&["a", "b"]);
    let keysets = |action: &str| {
        let users = ash::read(by("name"), opts! { action: action }).unwrap();
        users.iter().filter(|user| Page::keyset_of(user).is_some()).count()
    };
    assert_eq!((keysets("keyset"), keysets("unpaginated")), (0, 0));
    // Offset pages have them as well, when the action also has keyset pages.
    let page = ash::read(by("name"), opts! { page: limit(2) }).unwrap().into_page().unwrap();
    assert_eq!(page.type_, PageType::Offset);
    assert!(page.iter().all(|user| Page::keyset_of(user).is_some()));
    let page = read(by("name"), limit(1)).unwrap();
    assert_eq!(names(&ash::page(&page, PageRequest::Next).unwrap()), "b");

    config::update(|config| config.show_keysets_for_all_actions = true);
    assert_eq!((keysets("keyset"), keysets("unpaginated")), (2, 2));
    drop(guard);
}

mod secrets {
    use super::*;

    #[test]
    fn pages_follow_each_other() {
        let _guard = configure(|_| ());
        users(&["0", "1", "2"]);
        let unsigned = keyset_of(&read(by("name"), limit(1)).unwrap()[0]);
        set_secret("secret");
        let page = read(by("name"), limit(1)).unwrap();
        assert_eq!(names(&ash::page(&page, PageRequest::Next).unwrap()), "1");
        let signed = keyset_of(&page[0]);

        assert_invalid_keyset(read(by("name"), limit(1).after(unsigned)));
        let mut tampered = STANDARD.decode(&signed).unwrap();
        tampered[20] ^= 1;
        let tampered = STANDARD.encode(tampered);
        assert_invalid_keyset(read(by("name"), limit(1).after(tampered)));
        // Too short to be encrypted.
        let short = STANDARD.encode(r#"["0"]"#);
        let query = by("name");
        assert_invalid_keyset(keyset::filter(
            &query,
            &short,
            &query.sort,
            keyset::Direction::After,
        ));
        set_secret("other secret");
        assert_invalid_keyset(read(by("name"), limit(1).after(signed)));
    }

    #[test]
    fn hidden_values_do_not_stop_pages() {
        let _guard = configure(|config| config.keyset_signing_secret = Some("secret".into()));
        for (name, salary) in [("a", 50_000), ("b", 123_456), ("c", 99_999)] {
            let input = map! { name: name, salary: salary };
            ash::create_input(ConfigEmployee, input, opts! { authorize: false }).unwrap();
        }
        let query = ConfigEmployee::query().sort([("salary", SortOrder::Desc)]);
        let opts = opts! { actor: map! { name: "a" }, page: limit(1) };
        let mut page = ash::read(query, opts).unwrap().into_page().unwrap();
        let mut found = vec![names(&page)];
        while page.more {
            assert!(page[0]["salary"].is_forbidden_field());
            let keyset = STANDARD.decode(keyset_of(&page[0])).unwrap();
            assert!(!String::from_utf8_lossy(&keyset).contains("123456"));
            page = ash::page(&page, PageRequest::Next).unwrap();
            found.push(names(&page));
        }
        assert_eq!(found, ["b", "c", "a"]);
    }

    #[test]
    fn can_not_be_empty() {
        let _guard = configure(|config| config.keyset_signing_secret = Some(vec![]));
        users(&["0"]);
        let error = std::panic::catch_unwind(|| read(by("name"), limit(1))).unwrap_err();
        let message = error.downcast_ref::<&str>().unwrap();
        assert!(message.contains("got an empty string"), "{message}");
    }

    #[test]
    fn the_size_is_only_limited_without_one() {
        let _guard = configure(|_| ());
        users(&["0", "1"]);
        let after_first = |max: usize| {
            let first = read(by("name"), limit(1)).unwrap();
            config::update(|config| config.max_keyset_byte_size = max);
            read(by("name"), limit(1).after(keyset_of(&first[0])))
        };
        assert_invalid_keyset(after_first(1));
        set_secret("secret");
        assert_eq!(names(&after_first(1).unwrap()), "1");
    }
}

#[test]
fn keysets_of_sensitive_fields_are_not_in_errors() {
    let _guard = configure(|config| config.redact_sensitive_values_in_errors = true);
    users(&["0", "1"]);
    // The keyset was made for another sort.
    let error = |sort: &str| {
        let keyset = keyset_of(&read(by(sort), limit(1)).unwrap()[0]);
        let query = by(sort).sort("subname");
        (assert_invalid_keyset(read(query, limit(1).after(keyset.clone()))), keyset)
    };
    let (text, keyset) = error("secret_name");
    assert!(text.contains("**redacted**") && !text.contains(&keyset), "{text}");
    let (text, keyset) = error("name");
    assert!(text.contains(&keyset), "{text}");
}

/// Values that JSON can not hold are only in keysets that are encrypted.
mod values_without_a_public_form {
    use super::*;

    fn data(i: i64) -> Value {
        Value::from((atom!("a"), i))
    }
    fn setup() {
        for i in 0..5 {
            let input = map! { name: "term", data: data(i) };
            ash::create_input(ConfigUser::resource(), input, ()).unwrap();
        }
    }
    #[track_caller]
    fn assert_needs_secret(error: AshError, sort: &str) {
        let text = error.to_string();
        assert!(text.contains(sort) && text.contains("keyset_signing_secret"), "{text}");
    }

    #[test]
    fn pages() {
        let _guard = configure(|_| ());
        setup();
        assert_needs_secret(read(by("data"), limit(1)).unwrap_err(), "sorted by :data");
        let untyped = ConfigUser::query().sort([(expr!(data), SortOrder::Asc)]);
        let error = read(untyped, limit(1)).unwrap_err();
        assert!(error.to_string().contains("Ash.Type.Term"), "{error}");
        assert_needs_secret(error, "sorted by the expression `data`");
        set_secret("secret");
        let page = read(by("data"), limit(1)).unwrap();
        assert_eq!(page[0]["data"], data(0));
        assert_eq!(ash::page(&page, PageRequest::Next).unwrap()[0]["data"], data(1));
    }

    #[test]
    fn streams() {
        let _guard = configure(|config| config.default_page_type = PageType::Offset);
        setup();
        let stream = |batch_size: usize| {
            let opts = opts! {
                batch_size: batch_size, stream_with: ash::opts::StreamStrategy::Keyset,
            };
            let users = ash::stream(by("data"), opts)?;
            users.map(|user| Ok(user?.value("data"))).collect::<Result<Vec<_>>>()
        };
        let everything: Vec<Value> = (0..5).map(data).collect();
        assert_needs_secret(stream(2).unwrap_err(), "sorted by :data");
        // No keyset is needed when everything is in the first batch.
        assert_eq!(stream(5).unwrap(), everything);
        set_secret("secret");
        assert_eq!(stream(2).unwrap(), everything);
    }

    #[test]
    fn bulk_updates_of_records_with_such_a_primary_key() {
        let _guard = configure(|config| config.default_page_type = PageType::Offset);
        for code in ["a", "b", "c"] {
            ash::create_input(ConfigCoded::resource(), map! { code: code }, ()).unwrap();
        }
        let update = || {
            let opts = opts! {
                strategy: &[BulkStrategy::Stream], batch_size: 2, return_errors: true,
            };
            ash::bulk_update(ConfigCoded, "update", map! { count: 1 }, opts)
        };
        let counts = || -> Value {
            let coded = ash::read(ConfigCoded, ()).unwrap();
            coded.iter().map(|coded| coded.value("count")).collect()
        };
        let mut result = update();
        assert_eq!(result.status, BulkStatus::Error);
        assert_needs_secret(result.errors.take().unwrap().remove(0), "sorted by :code");
        assert_eq!(counts(), list![(), (), ()]);
        set_secret("secret");
        assert_eq!(update().status, BulkStatus::Success);
        assert_eq!(counts(), list![1, 1, 1]);
    }
}

static THREADS: Mutex<Vec<ThreadId>> = Mutex::new(vec![]);
/// Notes which thread runs the query.
fn note_thread(_: &[Value]) -> Value {
    THREADS.lock().unwrap().push(std::thread::current().id());
    true.into()
}

#[test]
fn records_are_counted_in_another_thread() {
    let guard = configure(|_| ());
    ash::create_input(ConfigShared, map! { name: "a" }, ()).unwrap();
    let threads = || {
        THREADS.lock().unwrap().clear();
        let query = ConfigShared::query().filter(expr!(fragment(note_thread, name)));
        let page = ash::read(query, opts! { page: limit(1).count(true) }).unwrap();
        assert_eq!(page.into_page().unwrap().count, Some(1));
        let here = std::thread::current().id();
        let threads = THREADS.lock().unwrap();
        (threads.len(), threads.iter().filter(|thread| **thread == here).count())
    };
    assert_eq!(threads(), (2, 1));
    config::update(|config| config.disable_async = true);
    assert_eq!(threads(), (2, 2));
    drop(guard);
}

#[test]
fn input_can_be_limited_to_a_depth() {
    let guard = configure(|config| config.max_input_depth = 3);
    let nested = |depth: usize| {
        (0..depth).fold(map! { title: "a" }, |inner, _| map! { not: Value::from(inner) })
    };
    let is_valid = |depth: usize| ConfigPost::query().filter_input(nested(depth)).valid;
    assert!(is_valid(2) && !is_valid(3));
    assert!(serde_json::from_str::<Value>("[[[1]]]").is_ok());
    assert!(serde_json::from_str::<Value>("[[[[1]]]]").is_err());
    config::update(|config| config.max_input_depth = 10);
    assert!(is_valid(9) && !is_valid(10));
    drop(guard);
}

#[test]
fn loading_can_ignore_what_the_action_loads() {
    let _guard = configure(|config| config.keep_read_action_loads_when_loading = false);
    users(&["a"]);
    let user = ash::read_one(ConfigUser, ()).unwrap().unwrap();
    let input = map! { title: "title", user_id: user.value("id") };
    let post = ash::create_input(ConfigPost::resource(), input, ()).unwrap();
    let post = ash::load(post, "user", ()).unwrap();
    assert!(post["title_length"].is_not_loaded());
    // The action still decides about related records.
    let user = ash::load(user, "posts", ()).unwrap();
    assert_eq!(user.related_list("posts")[0]["title_length"], 5.into());
    assert_eq!(ash::read(ConfigPost, ()).unwrap()[0]["title_length"], 5.into());
}

#[test]
fn hooks_that_load_something_too_late_are_warned_about() {
    let messages = Arc::new(Mutex::new(vec![]));
    let logged = messages.clone();
    let _guard = configure(|config| {
        config.logger = Arc::new(move |level, message| {
            logged.lock().unwrap().push((level, message.to_owned()));
        });
    });
    users(&["a"]);
    let users = ash::read(ConfigUser, opts! { action: "too_late" }).unwrap();
    assert!(users[0]["posts"].is_not_loaded());
    let messages = messages.lock().unwrap();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0].0, LogLevel::Warn);
    let expected = "Cannot add load statements in before_action hooks on read actions";
    assert!(messages[0].1.contains(expected), "{messages:?}");
}
