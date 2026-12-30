//! The settings that change defaults and warnings. The configuration belongs to the whole process,
//! so these tests have a binary of their own, and run one after the other.

use ash::config::{self, Config, LogLevel, MissedNotifications};
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::resource::{Extension, Relationship, ResourceDsl};
use ash::types;
use ash::{BulkStatus, DomainRef};
use parking_lot::{Mutex, MutexGuard};
use std::sync::Arc;

static CONFIGURED: Mutex<()> = Mutex::new(());
static LOGGED: Mutex<Vec<String>> = Mutex::new(vec![]);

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
/// Also captures what is logged, for [`logged`].
fn configure(change: impl FnOnce(&mut Config)) -> Configured {
    let guard = CONFIGURED.lock();
    let before = config::get();
    config::update(|config| {
        config.logger = Arc::new(|_, message| LOGGED.lock().push(message.to_owned()));
        change(config);
    });
    LOGGED.lock().clear();
    Configured { before, _only_one: guard }
}
fn logged(text: &str) -> usize {
    LOGGED.lock().drain(..).filter(|message| message.contains(text)).count()
}

domain! { Settings; resources { allow_unregistered? true } }

struct Quiet;
impl Notifier for Quiet {
    fn notify(&self, _: &Notification) {}
}
resource! {
    Post, domain: Settings, data_layer: Ets, notifiers: [Quiet];
    ets { private? true  transaction_group :config_posts }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, sensitive?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        create :hooked {
            accept [:title]
            change before_transaction(|changeset, _| Ok(changeset))
            change after_transaction(|_, result, _| result)
        }
        create :refused { validate |_, _| Err("no".into()) }
        read :in_steps {
            prepare after_action(|_, posts, _| Ok(renamed(posts, "a")))
            prepare after_action(|_, posts, _| Ok(renamed(posts, "b")))
        }
    }
}
fn renamed(posts: Vec<Record>, suffix: &str) -> Vec<Record> {
    let rename = |post: Record| {
        let title = format!("{}{suffix}", post["title"]);
        post.with("title", title)
    };
    posts.into_iter().map(rename).collect()
}
fn create(action: &str) -> Result<Record> {
    let input = if action == "refused" {
        map! {}
    } else {
        map! { title: "t" }
    };
    ash::create(Changeset::for_create(Post, action, input, ()), ())
}
/// The definition is built when this is called, so it sees the current configuration.
fn definition(name: &str) -> Resource {
    let post = ResourceDsl::new(format!("ConfigTest.{name}").as_str())
        .add(ash::resource::Attribute::uuid_primary_key("id"))
        .add(ash::resource::DefaultAction::new(ash::resource::ActionType::Update))
        .add(Action::update("rename"))
        .add(Action::destroy("remove"))
        .add(Relationship::belongs_to("author", "Author"));
    post.build().unwrap()
}

#[test]
fn defaults_of_definitions() {
    let defaults = |post: Resource| {
        let requires = |name: &str| post.action(name).unwrap().require_atomic;
        let author = post.relationship("author").unwrap();
        (
            [requires("rename"), requires("remove"), requires("update")],
            author.allow_forbidden_field,
            post.attribute("author_id").unwrap().type_.clone(),
        )
    };
    let guard = configure(|_| {});
    let expected = ([true, true, false], false, "uuid".into());
    assert_eq!(defaults(definition("Defaults")), expected);
    drop(guard);
    let _guard = configure(|config| {
        config.require_atomic_by_default = false;
        config.default_actions_require_atomic = true;
        config.allow_forbidden_field_for_relationships_by_default = true;
        config.default_belongs_to_type = "integer".into();
    });
    let expected = ([false, false, true], true, "integer".into());
    assert_eq!(defaults(definition("OtherDefaults")), expected);
}

#[test]
fn bulk_actions_can_return_errors_by_default() {
    let run = || ash::bulk_create([map! {}, map! {}], Post::resource(), "refused", ());
    let guard = configure(|_| {});
    let result = run();
    assert_eq!((result.status, result.error_count), (BulkStatus::Error, 2));
    assert!(result.errors.is_none_or(|errors| errors.is_empty()));
    drop(guard);
    let _guard = configure(|config| config.bulk_actions_default_to_errors = true);
    let result = run();
    // It also stops at the first error
    assert_eq!((result.error_count, result.errors.unwrap().len()), (1, 1));
}

#[test]
fn transactions_can_roll_back_on_errors() {
    use ash::data_layer::{TransactionReason, transaction_with};
    for (rolls_back, remaining) in [(false, 1), (true, 0)] {
        let _guard = configure(|config| config.transaction_rollback_on_error = rolls_back);
        Ets::stop(Post::resource()).unwrap();
        let reason = TransactionReason::custom();
        let result = transaction_with(&[Post::resource()], None, &reason, None, || {
            create("create")?;
            Err::<(), AshError>("failed".into())
        });
        assert!(result.is_err());
        assert_eq!(ash::count(Post, ()).unwrap(), remaining);
    }
}

#[test]
fn hooks_of_reads_can_run_in_order() {
    for (in_order, title) in [(false, "tba"), (true, "tab")] {
        let _guard = configure(|config| config.read_action_after_action_hooks_in_order = in_order);
        Ets::stop(Post::resource()).unwrap();
        create("create").unwrap();
        let posts = ash::read(Post, opts! { action: "in_steps" }).unwrap();
        assert_eq!(posts[0]["title"], title.into());
    }
}

#[test]
fn everything_can_run_in_one_thread() {
    // Tables that are private to a thread are only used by that one anyway.
    resource! {
        Shared, domain: Settings, data_layer: Ets;
        attributes { uuid_primary_key :id }
        actions {
            read :slow {
                timeout 20
                prepare after_action(|_, records, _| {
                    std::thread::sleep(std::time::Duration::from_millis(60));
                    Ok(records)
                })
            }
        }
    }
    let guard = configure(|_| {});
    let read = || ash::read(Shared, opts! { action: "slow" });
    assert!(read().unwrap_err().has_kind(ErrorKind::Timeout));
    drop(guard);
    let _guard = configure(|config| config.disable_async = true);
    // Then there is nothing that could stop it.
    read().unwrap();
}

#[test]
fn missed_notifications() {
    let run = || {
        ash::data_layer::transaction(
            &[Post::resource()],
            None,
            &ash::data_layer::TransactionReason::custom(),
            || create("create"),
        )
    };
    let missed = "Missed 1 notifications in action";
    let guard = configure(|_| {});
    run().unwrap();
    assert_eq!(logged(missed), 1);
    drop(guard);
    let guard = configure(|config| config.missed_notifications = MissedNotifications::Ignore);
    run().unwrap();
    assert_eq!(logged(missed), 0);
    drop(guard);
    let _guard = configure(|config| config.missed_notifications = MissedNotifications::Raise);
    let error = run().unwrap_err().to_string();
    assert!(error.contains(missed), "{error}");
}

#[test]
fn warnings_about_hooks_inside_of_transactions() {
    let run = |context: Map| {
        let opts = opts! { return_notifications: true };
        ash::transact_with(&[Post::resource()], opts, || {
            let changeset = Changeset::new(Post::resource()).set_context(context.clone());
            ash::create(Changeset::for_create(changeset, "hooked", (), ()), ())
        })
        .unwrap();
        logged("but there is an ongoing transaction")
    };
    let guard = configure(|_| {});
    assert_eq!(run(map! {}), 2);
    assert_eq!(run(map! { "warn_on_transaction_hooks?": false }), 0);
    drop(guard);
    let _guard = configure(|config| config.warn_on_transaction_hooks = false);
    assert_eq!(run(map! {}), 0);
}

#[test]
fn sensitive_values_can_be_shown() {
    // What is shown of records is decided once.
    let inspect = |name: &str| {
        let secret = ash::resource::Attribute {
            sensitive: true,
            ..ash::resource::Attribute::new("title", "string")
        };
        let post = ResourceDsl::new(format!("ConfigTest.{name}").as_str()).add(secret);
        format!("{:?}", Record::new(post.build().unwrap()).with("title", "secret"))
    };
    let filter = || Post::query().filter(expr!(title == "secret"));
    let guard = configure(|_| {});
    assert!(!inspect("Hidden").contains("title"));
    assert!(!format!("{:?}", filter()).contains("secret"));
    drop(guard);
    let _guard = configure(|config| config.show_sensitive = true);
    assert!(inspect("Shown").contains("title: \"secret\""));
    assert!(format!("{:?}", filter()).contains("secret"));
}

resource! {
    Guarded, domain: Settings, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read] }
    policies { policy always() { authorize_if always() } }
}

#[test]
fn a_configured_tracer_gets_every_span_once() {
    use ash::tracer::simple::{Simple, gather_spans};
    use ash::tracer::{SpanType, TracerRef};
    let checks = |opts: Opts| {
        gather_spans();
        assert!(ash::can((Guarded, "read"), (), opts).unwrap());
        let type_ = SpanType::Authorization("run_checks".into());
        gather_spans().iter().filter(|span| span.type_ == type_).count()
    };
    let guard = configure(|config| config.tracer = vec![TracerRef::new(Simple)]);
    assert_eq!(checks(opts! {}), 1);
    assert_eq!(checks(opts! { tracer: TracerRef::new(Simple) }), 1);
    drop(guard);
    let _guard = configure(|_| {});
    assert_eq!(checks(opts! {}), 0);
}

#[test]
fn types_can_be_configured() {
    let guard = configure(|_| {});
    let bytes = |version: u8| {
        let mut bytes = *b"0123456789abcdef";
        bytes[6] = (version << 4) | (bytes[6] & 0x0f);
        bytes[8] = 0x80 | (bytes[8] & 0x3f);
        Value::Binary(bytes.as_slice().into())
    };
    let cast = |version: u8| types::cast_input(&"uuid_v7".into(), bytes(version), &kw! {}).is_ok();
    assert_eq!((cast(7), cast(4)), (true, false));
    assert!(types::get_type("title_text").is_none());
    drop(guard);
    let _guard = configure(|config| {
        config.match_v4_uuids_in_uuid_v7 = true;
        config.custom_types.push(("title_text".into(), "string".into()));
    });
    assert_eq!((cast(7), cast(4)), (true, true));
    assert_eq!(types::get_type("title_text"), Some("string".into()));
    resource! {
        Titled;
        attributes { uuid_primary_key :id  attribute :title, :title_text }
    }
    assert_eq!(Titled::resource().attribute("title").unwrap().type_, "string".into());
}

#[test]
fn foreign_keys_of_other_types() {
    resource! { Author, data_layer: Ets; attributes { uuid_primary_key :id } }
    let book = |name: &str| {
        let author = Relationship {
            attribute_type: "string".into(),
            ..Relationship::belongs_to("author", Author::resource())
        };
        let book = ResourceDsl::new(format!("ConfigTest.{name}").as_str())
            .tap(|dsl| dsl.data_layer = Some(&Ets))
            .add(ash::resource::Attribute::uuid_primary_key("id"))
            .add(author);
        book.build().unwrap().verification().warnings.clone()
    };
    let guard = configure(|_| {});
    let warnings = book("Book");
    assert!(warnings[0].contains("may not be compatible"), "{warnings:?}");
    drop(guard);
    let _guard = configure(|config| {
        config.compatible_foreign_key_types.push(("string".into(), "uuid".into()));
    });
    assert_eq!(book("CompatibleBook"), [""; 0]);
}

#[test]
fn embedded_values_can_be_kept_from_knowing_their_source() {
    resource! {
        Address, data_layer: :embedded;
        attributes { attribute :city, :string, public?: true  attribute :known, :boolean }
        changes {
            change |changeset: Changeset, _| {
                let known = types::embedded::source(&changeset.context).is_some();
                changeset.force_change_attribute("known", known)
            }
        }
    }
    let known = |name: &str| {
        let attribute = ash::resource::Attribute {
            public: true,
            ..ash::resource::Attribute::new("address", Address::resource())
        };
        let person = ResourceDsl::new(format!("ConfigTest.{name}").as_str())
            .tap(|dsl| {
                dsl.domain = Some(DomainRef::of::<Settings>());
                dsl.data_layer = Some(&Ets);
                dsl.require_primary_key = false;
            })
            .add(attribute)
            .add(Action::create("create").tap(|a| a.accept = Some(["address"].into())));
        let input = map! { address: map! { city: "Oslo" } };
        let changeset = Changeset::for_create(person.build().unwrap(), "create", input, ());
        ash::create(changeset, ()).unwrap()["address"].field("known")
    };
    let guard = configure(|_| {});
    assert_eq!(known("Person"), true.into());
    drop(guard);
    let _guard = configure(|config| config.include_embedded_source_by_default = false);
    assert_eq!(known("PersonWithoutSource"), false.into());
}

struct Archival;
impl Extension for Archival {
    fn name(&self) -> Atom {
        atom!("ConfigTest.Archival")
    }
}
resource! {
    Archived, domain: Archive, extensions: [Archival];
    attributes { uuid_primary_key :id }
}
domain! { Archive; resources { resource Archived } }
domain! { Forgotten; }
domain! { ForgottenOnPurpose, validate_config_inclusion?: false; }

#[test]
fn domains_of_the_application() {
    let warnings = |domain: Domain| domain.verification().warnings.join("\n");
    let _guard = configure(|config| config.domains = vec![DomainRef::of::<Archive>()]);
    assert!(warnings(Forgotten::domain()).contains("is not present in the configured domains"));
    assert_eq!(warnings(ForgottenOnPurpose::domain()), "");
    assert_eq!(warnings(Archive::domain()), "");
    assert_eq!(ash::domain::info::configured_domains(), [Archive::domain()]);
    let extensions = ash::domain::info::extensions_in_use();
    assert!(extensions.iter().any(|extension| extension.name() == "ConfigTest.Archival"));
}

domain! { Picky; resources { allow |resource| resource.name().ends_with("Accepted") } }
resource! {
    Accepted, domain: Picky;
    attributes { uuid_primary_key :id }
}
resource! {
    AlsoAccepted, domain: Picky;
    attributes { uuid_primary_key :id }
}
resource! {
    KnownAccepted, domain: Picky, validate_domain_inclusion?: false;
    attributes { uuid_primary_key :id }
}

#[test]
fn resources_should_be_listed() {
    let warnings = |resource: Resource| {
        resource.verify().unwrap();
        resource.verification().warnings.len()
    };
    let guard = configure(|_| {});
    assert_eq!(warnings(Accepted::resource()), 1);
    assert_eq!(warnings(KnownAccepted::resource()), 0);
    assert_eq!(warnings(Post::resource()), 0);
    drop(guard);
    let _guard = configure(|config| config.validate_domain_resource_inclusion = false);
    assert_eq!(warnings(AlsoAccepted::resource()), 0);
}

#[test]
fn messages_have_a_level() {
    let _guard = configure(|config| config.log_level = LogLevel::Warn);
    config::log(LogLevel::Info, "info");
    config::log(LogLevel::Error, "error");
    config::log_with(LogLevel::Debug, || panic!("the message is not needed"));
    assert_eq!(*LOGGED.lock(), ["error"]);
}

#[test]
fn policies_can_be_logged_for_a_request() {
    resource! {
        Guarded, domain: Settings, data_layer: Ets, authorizers: [ash::policy::PolicyAuthorizer];
        attributes { uuid_primary_key :id }
        actions { defaults [:read] }
        policies { policy always() { authorize_if actor_attribute_equals(:admin, true) } }
        code_interface { define :list, action: :read }
    }
    let _guard = configure(|_| {});
    let can = |admin: bool, opts: Opts| {
        let can = ash::can((Guarded, "read"), map! { admin: admin }, opts).unwrap();
        assert_eq!(can, admin);
        logged("authorize if: actor.admin == true")
    };
    assert_eq!((can(true, Opts::new()), can(false, Opts::new())), (0, 0));
    assert_eq!((can(true, opts! { log: true }), can(false, opts! { log: true })), (1, 1));
    assert!(!Guarded::can_list(map! { admin: false }, (), opts! { log: true }).unwrap());
    assert_eq!(logged("authorize if: actor.admin == true"), 1);
}

/// What manifests say about filters depends on the configuration and on data layers.
mod capabilities_of_manifests {
    use super::*;
    use ash::data_layer::{DataLayer, DlQuery, Feature};
    use ash::expr::{CustomExpression, FunctionRef};
    use ash::manifest::generator::{build_capabilities, resolve_custom_expressions, resolve_type};

    /// `is_loud(text)`
    struct IsLoud;
    impl CustomExpression for IsLoud {
        fn name(&self) -> Atom {
            atom!("is_loud")
        }
        fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
            vec![vec![("string".into(), kw! {})]]
        }
        fn expression(&self, _: Atom, arguments: &[Expr]) -> Option<Expr> {
            Some(expr!(contains(^arguments[0].clone(), "!")))
        }
        fn predicate(&self) -> bool {
            true
        }
    }
    struct Crashing;
    impl DataLayer for Crashing {
        fn name(&self) -> Atom {
            atom!("ConfigTest.Crashing")
        }
        fn can(&self, _: Resource, _: Feature<'_>) -> bool {
            false
        }
        fn functions(&self, _: Resource) -> Vec<FunctionRef> {
            panic!("boom")
        }
        fn resource_to_query(&self, _: Resource, _: Option<Domain>) -> DlQuery {
            DlQuery::new(())
        }
    }

    #[test]
    fn predicates_among_custom_expressions() {
        let _guard = configure(|config| config.custom_expressions = vec![&IsLoud]);
        let (filter, _) = build_capabilities(&[]);
        assert_eq!(filter.custom_expressions.len(), 1);
        assert!(filter.custom_expressions[0].predicate);
        assert_eq!(filter.predicate_custom_expressions, [atom!("is_loud")]);
        let of_type = |name: &str| {
            let type_ = resolve_type(&name.into(), &kw! {});
            let found = resolve_custom_expressions(&type_, &filter);
            found.iter().map(|expression| expression.name).collect::<Vec<_>>()
        };
        assert_eq!(of_type("string"), [atom!("is_loud")]);
        assert!(of_type("integer").is_empty());
    }
    #[test]
    fn data_layers_that_crash_are_logged() {
        let _guard = configure(|_| {});
        let crashing = ResourceDsl::new("ConfigTest.OnCrashing")
            .tap(|dsl| dsl.data_layer = Some(&Crashing))
            .add(ash::resource::Attribute::uuid_primary_key("id"))
            .build()
            .unwrap();
        let (filter, _) = build_capabilities(&[crashing]);
        assert_eq!(filter.functions.len(), build_capabilities(&[]).0.functions.len());
        assert_eq!(logged("ConfigTest.Crashing.functions/1 raised"), 1);
    }
}

resource! {
    pub Article, domain: Tagging, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    relationships { many_to_many :tags, Tag, through: ArticleTag, public?: true }
    actions {
        defaults [:read, create: []]
        create :with_tags {
            argument :tags, {:array, :map}
            change manage_relationship(:tags, type: :create)
        }
        update :destroy_tags {
            require_atomic? false
            argument :tags, {:array, :map}
            change manage_relationship(:tags, on_match: {:destroy, :destroy})
        }
    }
}
resource! {
    pub Tag, domain: Tagging, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    actions { defaults [:read, :destroy, create: [:name]] }
}
resource! {
    pub ArticleTag, domain: Tagging, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :destroy, create: :*] }
    relationships {
        belongs_to :article, Article, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :tag, Tag, primary_key?: true, allow_nil?: false, public?: true
    }
}
domain! { pub Tagging; resources { resource Article  resource Tag  resource ArticleTag } }

/// `on_match: {:destroy, action}` only names the action of the related resource, and destroys the link
/// alone unless this setting says otherwise.
#[test]
fn matches_can_be_destroyed_with_their_link_by_default() {
    for (both, tags_left) in [(false, 1), (true, 0)] {
        let _configured = configure(|c| c.many_to_many_destroy_destination_on_match = both);
        let input = map! { tags: [map! { name: "a" }] };
        let article = ash::create_input(Article, input, opts! { action: "with_tags" }).unwrap();
        let article = ash::load(article, ["tags"], ()).unwrap();
        let input = map! { tags: [map! { id: &article.related_list("tags")[0]["id"] }] };
        ash::update_input(&article, input, opts! { action: "destroy_tags" }).unwrap();
        assert_eq!(ash::count(ArticleTag, ()).unwrap(), 0);
        assert_eq!(ash::count(Tag, ()).unwrap(), tags_left);
        ash::data_layer::ets::Ets::stop(Tag::resource()).unwrap();
    }
}
