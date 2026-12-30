//! Objects that carry the actor, tenant and context, given as the `scope` option.

use ash::prelude::*;
use ash::{Opts, Scope};

domain! {
    pub TestDomain, name: "ScopeTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}
domain! {
    pub RequireActorDomain, name: "ScopeTest.RequireActorDomain", validate_config_inclusion?: false;
    authorization {
        require_actor? true
        authorize :when_requested
    }
    resources { allow_unregistered? true }
}

resource! {
    pub MultiTenantResource, name: "ScopeTest.MultiTenantResource", domain: TestDomain, data_layer: Ets;
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :tenant_id, :string, allow_nil?: false, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :soft_destroy {
            soft? true
            require_atomic? false
            change |changeset, context| match context.actor() {
                Value::Nil => changeset.add_error("actor is required"),
                _ => changeset,
            }
        }
    }
}
resource! {
    pub Post, name: "ScopeTest.Post", domain: RequireActorDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, :destroy, create: [:title]]
        update :publish {
            accept []
            change set_attribute(:published, true)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :published, :boolean, default: false, public?: true
    }
}

#[derive(Clone)]
struct MyScope {
    actor: Value,
    tenant: Value,
}
impl Scope for MyScope {
    fn actor(&self) -> Option<Value> {
        Some(self.actor.clone())
    }
    fn tenant(&self) -> Option<Value> {
        Some(self.tenant.clone())
    }
    fn authorize(&self) -> Option<bool> {
        Some(false)
    }
}
fn scope(actor: impl Into<Value>, tenant: impl Into<Value>) -> MyScope {
    MyScope { actor: actor.into(), tenant: tenant.into() }
}

mod maps {
    use super::*;

    fn shared_of(scope: Map) -> Option<Map> {
        Opts::from_scope(scope).context
    }

    #[test]
    fn shared_context() {
        let shared = map! { application: "test_app", user_id: 123 };
        let expected = Some(map! { shared: shared.clone() });
        assert_eq!(shared_of(map! { context: map! { shared: shared.clone() } }), expected);
        assert_eq!(shared_of(map! { shared: shared }), expected);
        assert_eq!(shared_of(map! { shared: map! {} }), Some(map! { shared: map! {} }));
        assert_eq!(shared_of(map! { actor: "me" }), None);
        assert_eq!(shared_of(map! { context: map! { other: 1 } }), Some(map! {}));
        let both = map! {
            shared: map! { application: "top_level" },
            context: map! { shared: map! { application: "nested", other: 1 } },
        };
        let merged = map! { shared: map! { application: "top_level", other: 1 } };
        assert_eq!(shared_of(both), Some(merged));
    }

    #[test]
    fn everything_else() {
        let opts = Opts::from_scope(map! { actor: "me", tenant: "org_42", "authorize?": true });
        assert_eq!(opts.actor, Some("me".into()));
        assert_eq!(opts.tenant, Some("org_42".into()));
        assert_eq!(opts.authorize, Some(true));
        assert_eq!(Opts::from_scope(map! { actor: Value::Nil }).actor, Some(Value::Nil));
        assert_eq!(Opts::from_scope(map! { tenant: "a" }).actor, None);
        assert_eq!(Opts::from_scope(map! { tenant: "a" }).tracer, []);

        use ash::tracer::{TracerRef, simple::Simple};
        let tracer = TracerRef::new(Simple);
        let one = Value::opaque(tracer.clone());
        for tracers in [one.clone(), list![one]] {
            assert_eq!(
                Opts::from_scope(map! { tracer: tracers }).tracer,
                std::slice::from_ref(&tracer)
            );
        }
    }

    #[test]
    fn given_options_win() {
        let opts = opts! {
            scope: map! { actor: "me", tenant: "a", shared: map! { a: 1, b: 1 } },
            actor: Value::Nil,
            context: map! { shared: map! { b: 2 } },
        }
        .apply_scope();
        assert_eq!(opts.actor, Some(Value::Nil));
        assert_eq!(opts.tenant, Some("a".into()));
        assert_eq!(opts.context, Some(map! { shared: map! { a: 1, b: 2 } }));
        assert!(opts.scope.is_none());
    }

    #[test]
    fn tracers_are_added_to_the_given_ones() {
        use ash::tracer::{SpanType, Tracer, TracerRef, simple::Simple};
        struct Silent;
        impl Tracer for Silent {
            fn start_span(&self, _: &SpanType, _: &str) {}
            fn stop_span(&self) {}
            fn get_span_context(&self) -> Value {
                Value::Nil
            }
            fn set_span_context(&self, _: Value) {}
        }
        let (simple, silent) = (TracerRef::new(Simple), TracerRef::new(Silent));
        let scope =
            map! { tracer: list![Value::opaque(simple.clone()), Value::opaque(silent.clone())] };
        let opts = opts! { scope: scope, tracer: silent.clone() }.apply_scope();
        assert_eq!(opts.tracer, [silent, simple]);
    }
}

mod checks {
    use super::*;

    resource! {
        Note, name: "ScopeTest.Note", domain: TestDomain, data_layer: Ets,
            authorizers: [PolicyAuthorizer];
        ets { private? true }
        multitenancy {
            strategy :attribute
            attribute :org
            global? true
        }
        attributes {
            uuid_primary_key :id
            attribute :org, :string, public?: true
        }
        policies { policy always() { authorize_if actor_present() } }
        actions { defaults [:read, create: :*] }
    }

    #[test]
    fn a_missing_actor_is_the_one_of_the_scope() {
        let marty = || scope(map! { id: 1 }, ());
        assert!(ash::can((Note, "read"), (), opts! { scope: marty() }).unwrap());
        assert!(!ash::can((Note, "read"), (), opts! { scope: scope((), ()) }).unwrap());
        assert!(ash::can((Note, "read"), map! { id: 2 }, opts! { scope: scope((), ()) }).unwrap());
        assert!(!ash::can((Note, "read"), (), ()).unwrap());
        let visible = ash::visible_fields(Note, (), &["org"], opts! { scope: marty() }).unwrap();
        assert_eq!(visible, [(atom!("org"), true)]);
    }

    #[test]
    fn scopes_without_a_tenant_keep_the_known_one() {
        let opts = || opts! { scope: scope(map! { id: 1 }, ()) };
        let changeset = Changeset::new(Note).set_tenant("a");
        let note = ash::create(Changeset::for_create(changeset, "create", (), opts()), ()).unwrap();
        assert_eq!(note["org"], "a".into());
        let of = |tenant: &str| ash::count(Query::new(Note).set_tenant(tenant), opts()).unwrap();
        assert_eq!((of("a"), of("b")), (1, 0));
    }
}

mod writes {
    use super::*;

    /// A record that does not know its tenant.
    fn record() -> Record {
        let params = map! { name: "original", tenant_id: "tenant_1" };
        let opts = opts! { tenant: "tenant_1" };
        let changeset = Changeset::for_create(MultiTenantResource, "create", params, opts);
        let mut record = ash::create(changeset, ()).unwrap();
        record.put_metadata("tenant", Value::Nil);
        record
    }

    #[test]
    fn update_with_the_tenant_of_the_scope() {
        let given = scope((), "tenant_1");
        let changeset = Changeset::for_update(
            record(),
            "update",
            map! { name: "updated" },
            opts! { scope: given.clone() },
        );
        let updated = ash::update(changeset, ()).unwrap();
        assert_eq!(updated.value("name"), Value::from("updated"));
        let changeset =
            Changeset::for_update(record(), "update", map! { name: "b" }, Opts::from_scope(given));
        assert_eq!(ash::update(changeset, ()).unwrap().value("name"), Value::from("b"));

        let given = scope((), "tenant_1");
        for opts in [opts! { scope: given.clone() }, Opts::from_scope(given).action("update")] {
            let updated = ash::update_input(&record(), map! { name: "c" }, opts).unwrap();
            assert_eq!(updated.value("name"), Value::from("c"));
        }
    }

    #[test]
    fn destroy_with_the_scope() {
        ash::destroy(record(), opts! { scope: scope((), "tenant_1") }).unwrap();
        let actor = map! { id: 1 };
        let opts = opts! { action: "soft_destroy", scope: scope(actor.clone(), "tenant_1") };
        ash::destroy(record(), opts).unwrap();
        let opts = opts! { action: "soft_destroy", actor: actor, tenant: "tenant_1" };
        ash::destroy(record(), opts).unwrap();
        let opts = opts! { action: "soft_destroy", scope: scope((), "tenant_1") };
        assert!(ash::destroy(record(), opts).is_err());
    }
}

mod bulk_actions {
    use super::*;
    use ash::BulkStatus;
    use ash::resource::BulkStrategy as Strategy;

    fn actor() -> Map {
        map! { id: 1 }
    }
    fn post() -> Record {
        let opts = opts! { actor: actor() };
        let changeset = Changeset::for_create(Post, "create", map! { title: "hello" }, opts);
        ash::create(changeset, ()).unwrap()
    }
    fn opts(strategy: Option<Strategy>) -> Opts {
        let opts = opts! { scope: scope(actor(), ()), return_records: true, return_errors: true };
        match strategy {
            Some(strategy) => opts.strategy(&[strategy]),
            None => opts,
        }
    }
    const STRATEGIES: [Strategy; 3] = [Strategy::Stream, Strategy::AtomicBatches, Strategy::Atomic];

    #[test]
    fn an_actor_is_required() {
        let changeset = Changeset::for_create(Post, "create", map! { title: "hello" }, ());
        assert!(ash::create(changeset, ()).is_err());
    }

    #[test]
    fn update_and_destroy() {
        for strategy in STRATEGIES {
            let post = post();
            let result = ash::bulk_update(vec![post.clone()], "publish", (), opts(Some(strategy)));
            assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
            assert_eq!(result.records.unwrap()[0].value("published"), Value::from(true));
            let result = ash::bulk_update(Query::new(Post), "publish", (), opts(Some(strategy)));
            assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
            let result = ash::bulk_destroy(vec![post], "destroy", (), opts(Some(strategy)));
            assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
        }
    }

    #[test]
    fn create() {
        let inputs = vec![map! { title: "a" }, map! { title: "b" }];
        let result = ash::bulk_create(inputs, Post, "create", opts(None));
        assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
        assert_eq!(result.records.unwrap().len(), 2);
    }

    #[test]
    fn update_many() {
        let result = ash::update_many([(post(), map! {})], Post, "publish", opts(None));
        assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
        assert_eq!(result.records.unwrap()[0].value("published"), Value::from(true));
    }

    #[test]
    fn spans_know_the_actor() {
        use ash::tracer::simple::{Simple, gather_spans};
        use ash::tracer::{SpanType, TracerRef};
        let traced = || opts(Some(Strategy::Stream)).tracer(TracerRef::new(Simple));
        let post = post();
        gather_spans();
        let results = [
            (SpanType::BulkUpdate, ash::bulk_update(vec![post.clone()], "publish", (), traced())),
            (
                SpanType::BulkCreate,
                ash::bulk_create([map! { title: "a" }], Post, "create", traced()),
            ),
            (SpanType::BulkDestroy, ash::bulk_destroy(vec![post], "destroy", (), traced())),
        ];
        let spans = gather_spans();
        for (type_, result) in results {
            assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
            let span = spans.iter().find(|span| span.type_ == type_).expect("there is a span");
            assert_eq!(span.metadata.get_atom("actor"), Some(&actor().into()), "{type_:?}");
        }
    }
}

#[test]
fn contexts_pass_on_what_is_shared() {
    let context = Context {
        actor: Some("me".into()),
        tenant: Some("org".into()),
        authorize: Some(true),
        source_context: map! { shared: map! { a: 1 }, private: 2 },
        ..Context::default()
    };
    let opts = opts! { scope: context }.apply_scope();
    assert_eq!(opts.actor, Some("me".into()));
    assert_eq!(opts.tenant, Some("org".into()));
    assert_eq!(opts.authorize, Some(true));
    assert_eq!(opts.context, Some(map! { shared: map! { a: 1 } }));
}
