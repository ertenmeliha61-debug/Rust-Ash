//! Tests for queries: building them, and what they become for a data layer.

use ash::data_layer::{DataLayer, DlQuery, DlResult, Feature};
use ash::domain::DomainDsl;
use ash::expr::RefField;
use ash::filter::Filter;
use ash::load::LoadItem;
use ash::page::PageOpts;
use ash::prelude::*;
use ash::query::{Aggregate, AggregateOpts, Combination, CombinationType, DataLayerQueryOpts};
use ash::query::{QueryCalculation, QueryPart};
use ash::resource::calculation::calculation_each;
use ash::resource::preparation::preparation_fn;
use ash::resource::validation::validation_fn;
use ash::resource::{
    ActionStep, ActionType, AggregateDef, AggregateKind, AggregateTarget, Argument, Attribute,
    CalculationDef, Multitenancy, MultitenancyStrategy, PreparationDef, Relationship, ResourceDsl,
    ValidationDef,
};
use ash::sort::{Sort, SortOrder};
use ash::{Context, DomainRef};
use std::sync::{Arc, LazyLock};

/// A data layer that supports everything, and whose queries are the list of steps they were built
/// with.
struct Recorder;
type Steps = Vec<String>;
fn step(query: DlQuery, step: String) -> DlResult<DlQuery> {
    let mut steps = query.take::<Steps>();
    steps.push(step);
    Ok(DlQuery::new(steps))
}
impl DataLayer for Recorder {
    fn name(&self) -> Atom {
        Atom::new("Recorder")
    }
    fn can(&self, _resource: Resource, _feature: Feature<'_>) -> bool {
        true
    }
    fn resource_to_query(&self, resource: Resource, _domain: Option<Domain>) -> DlQuery {
        DlQuery::new(vec![format!("from {resource:?}")])
    }
    fn filter(&self, query: DlQuery, filter: &Filter, _resource: Resource) -> DlResult<DlQuery> {
        step(query, format!("filter {:?}", filter.expression.as_ref().unwrap()))
    }
    fn sort(&self, query: DlQuery, sort: &Sort, _resource: Resource) -> DlResult<DlQuery> {
        let names: Vec<_> = sort.iter().map(|item| item.field.name().to_string()).collect();
        step(query, format!("sort {}", names.join(",")))
    }
    fn distinct(&self, query: DlQuery, distinct: &Sort, _: Resource) -> DlResult<DlQuery> {
        step(query, format!("distinct {}", distinct.len()))
    }
    fn distinct_sort(&self, query: DlQuery, sort: &Sort, _: Resource) -> DlResult<DlQuery> {
        step(query, format!("distinct_sort {}", sort.len()))
    }
    fn limit(&self, query: DlQuery, limit: usize, _: Resource) -> DlResult<DlQuery> {
        step(query, format!("limit {limit}"))
    }
    fn offset(&self, query: DlQuery, offset: usize, _: Resource) -> DlResult<DlQuery> {
        step(query, format!("offset {offset}"))
    }
    fn select(&self, query: DlQuery, select: &[Atom], _: Resource) -> DlResult<DlQuery> {
        step(query, format!("select {select:?}"))
    }
    fn lock(
        &self,
        query: DlQuery,
        lock: &ash::data_layer::LockType,
        _: Resource,
    ) -> DlResult<DlQuery> {
        step(query, format!("lock {lock:?}"))
    }
    fn set_tenant(&self, _: Resource, query: DlQuery, tenant: &Value) -> DlResult<DlQuery> {
        step(query, format!("tenant {tenant:?}"))
    }
    fn set_context(&self, _: Resource, query: DlQuery, context: &Map) -> DlResult<DlQuery> {
        let data_layer = context.get_atom("data_layer").and_then(Value::as_map);
        match data_layer.and_then(|context| context.get_atom("combination_fieldset")) {
            Some(fieldset) => step(query, format!("fieldset {fieldset:?}")),
            None => Ok(query),
        }
    }
    fn combination_of(
        &self,
        parts: Vec<(CombinationType, DlQuery)>,
        _: Resource,
        _: Option<Domain>,
    ) -> DlResult<DlQuery> {
        let part = |(type_, query): (CombinationType, DlQuery)| {
            format!("{} ({})", type_.as_str(), query.take::<Steps>().join("; "))
        };
        Ok(DlQuery::new(parts.into_iter().map(part).collect::<Steps>()))
    }
    fn add_aggregates(
        &self,
        query: DlQuery,
        aggregates: Vec<Aggregate>,
        _: Resource,
    ) -> DlResult<DlQuery> {
        step(query, format!("aggregates {}", aggregates.len()))
    }
    fn add_calculations(
        &self,
        query: DlQuery,
        calculations: Vec<(QueryCalculation, Expr)>,
        _: Resource,
    ) -> DlResult<DlQuery> {
        let names: Vec<_> = calculations.iter().map(|(c, _)| format!("{:?}", c.name)).collect();
        step(query, format!("calculations {}", names.join(",")))
    }
}
fn steps(query: &Query) -> Steps {
    query.data_layer_query().unwrap().take()
}
fn filter_step(query: &Query) -> String {
    let steps = steps(query);
    steps.iter().find_map(|step| step.strip_prefix("filter ")).unwrap().to_owned()
}

static DOMAIN: LazyLock<Domain> = LazyLock::new(|| {
    DomainDsl::new("QueryDomain").tap(|dsl| dsl.allow_unregistered = true).build().unwrap()
});
fn dsl(name: &str) -> ResourceDsl {
    ResourceDsl::new(name).tap(|dsl| {
        dsl.domain = Some(DomainRef::Resolved(*DOMAIN));
        dsl.data_layer = Some(&Recorder);
    })
}
fn public(name: &str, type_: &str) -> Attribute {
    Attribute { public: true, ..Attribute::new(name, type_) }
}

static USER: LazyLock<Resource> = LazyLock::new(|| {
    let by_id = Action::read("by_id").tap(|action| {
        action.arguments = vec![Argument { allow_nil: false, ..Argument::new("id", "uuid") }];
        action.filter = Some(expr!(id == ^arg(:id)));
    });
    let by_substring = Action::read("list_by_name_substring").tap(|action| {
        action.arguments = vec![Argument {
            constraints: kw! { min_length: 4 },
            ..Argument::new("name_substring", "string")
        }];
        action.filter = Some(expr!(contains(name, ^arg(:name_substring))));
    });
    let by_email = Action::read("by_email").tap(|action| {
        action.arguments = vec![Argument { sensitive: true, ..Argument::new("email", "string") }];
        action.filter = Some(expr!(email == ^arg(:email)));
    });
    let with_defaults = Action::read("with_defaults").tap(|action| {
        action.arguments = vec![
            Argument { default: Some(1.into()), ..Argument::new("page_number", "integer") },
            Argument { public: false, ..Argument::new("secret", "string") },
        ];
    });
    let mine = Action::read("mine").tap(|action| action.filter = Some(expr!(id == ^actor(:id))));
    dsl("QueryUser")
        .add(Attribute::uuid_primary_key("id"))
        .add(public("name", "string"))
        .add(Attribute { sensitive: true, ..public("email", "string") })
        .add(Attribute { select_by_default: false, ..public("notes", "string") })
        .add(Relationship { public: true, ..Relationship::belongs_to("best_friend", "QueryUser") })
        .add(Relationship {
            destination_attribute: Some(Atom::new("best_friend_id")),
            public: true,
            ..Relationship::has_many("friends_of", "QueryUser")
        })
        .add(CalculationDef {
            arguments: vec![
                Argument { default: Some("!".into()), ..Argument::new("suffix", "string") },
                Argument { allow_nil: false, ..Argument::new("times", "integer") },
                Argument { allow_expr: true, ..Argument::new("prefix", "string") },
            ],
            ..CalculationDef::new(
                "shout",
                "string",
                calculation_each(|record, _| Ok(record.value("name"))),
            )
        })
        .add(CalculationDef::new("greeting", "string", expr!("Hello " <> name)))
        .add(AggregateDef::new(
            "friend_count",
            AggregateKind::Count,
            AggregateTarget::Relationship(vec![Atom::new("friends_of")]),
        ))
        .add(Action::read("read").tap(|action| action.primary = true))
        .add(by_id)
        .add(by_substring)
        .add(by_email)
        .add(with_defaults)
        .add(mine)
        .build()
        .unwrap()
});
fn user() -> Query {
    Query::new(*USER)
}
fn kinds(query: &Query) -> Vec<ErrorKind> {
    query.errors.iter().map(|error| error.kind()).collect()
}
fn select(query: &Query) -> Vec<&str> {
    query.select.as_ref().unwrap().iter().map(Atom::as_str).collect()
}
const ID: &str = "0b6d1f0e-3c5e-4a37-9a3f-111111111111";

mod inspecting {
    use super::*;

    #[test]
    fn with_and_without_an_action() {
        assert_eq!(format!("{:?}", user()), "#Ash.Query<resource: QueryUser>");
        let query = user().for_read("by_id", map! { id: ID }, ());
        let text = format!("{query:?}");
        assert!(text.contains("action: :by_id"), "{text}");
        assert!(text.contains(&format!("arguments: %{{id: \"{ID}\"}}")), "{text}");
    }

    #[test]
    fn everything_that_is_set_is_shown() {
        let query = user()
            .sort([("name", SortOrder::Desc)])
            .limit(5)
            .offset(2)
            .select(&["name"])
            .load(("friends_of", LoadStatement::from("greeting")))
            .page(PageOpts::new().limit(1));
        let text = format!("{query:?}");
        for part in [
            "sort: [name: :desc]",
            "limit: 5",
            "offset: 2",
            "select: [:id, :name]",
            "load: [friends_of: #Ash.Query<resource: QueryUser, calculations: %{greeting: greeting}>]",
            "page: [limit: 1]",
        ] {
            assert!(text.contains(part), "{part} is missing in {text}");
        }
    }

    #[test]
    fn sensitive_arguments_are_hidden() {
        let query = user().for_read("by_email", map! { email: "fred" }, ());
        let text = format!("{query:?}");
        assert!(text.contains(r#"arguments: %{email: "**redacted**"}"#), "{text}");
        assert!(!text.contains("fred"), "{text}");
    }

    #[test]
    fn values_compared_with_sensitive_attributes_are_hidden() {
        for expr in [expr!(email == "fred"), expr!(contains(email, "fred"))] {
            let text = format!("{:?}", user().filter(expr));
            assert!(!text.contains("fred") && text.contains("**redacted**"), "{text}");
        }
    }

    #[test]
    fn combinations_are_shown_with_their_type() {
        let query = user().combination_of(vec![
            Combination::base().limit(1),
            Combination::union().sort("name").select(&["id"]),
        ]);
        let text = format!("{query:?}");
        assert!(text.contains("[#Ash.Query.Combination<limit: 1>, "), "{text}");
        assert!(text.contains("union #Ash.Query.Combination<sort: "), "{text}");
    }
}

mod for_read {
    use super::*;

    #[test]
    fn invalid_arguments() {
        let query = user().for_read("by_id", map! { id: "foobar" }, ());
        assert_eq!(kinds(&query), [ErrorKind::InvalidQueryArgument]);
        assert_eq!(query.errors[0].get_field(), Some(Atom::new("id")));
        assert!(!query.valid);

        let query = user().for_read("list_by_name_substring", map! { name_substring: "foo" }, ());
        assert_eq!(kinds(&query), [ErrorKind::InvalidQueryArgument]);
        assert_eq!(query.errors[0].data().vars.get("min"), Some(&Value::from(4)));
    }

    #[test]
    fn required_arguments() {
        for args in [map! {}, map! { id: () }] {
            let query = user().for_read("by_id", args, ());
            assert_eq!(kinds(&query), [ErrorKind::QueryRequired]);
            assert_eq!(query.errors[0].message_text(), "argument id is required");
        }
    }

    #[test]
    fn arguments_by_atom_or_string() {
        for args in [map! { id: ID }, map! { ("id"): ID }] {
            let query = user().for_read("by_id", args, ());
            assert_eq!(kinds(&query), []);
            assert_eq!(query.get_argument("id"), Value::from(ID));
            assert!(query.filter.is_some());
            assert_eq!(query.validated_for_action, Some(Atom::new("by_id")));
        }
    }

    #[test]
    fn defaults_and_private_arguments() {
        let query = user().for_read("with_defaults", (), ());
        assert_eq!(query.get_argument("page_number"), Value::from(1));
        let query = user().for_read("with_defaults", map! { page_number: () }, ());
        assert_eq!(query.fetch_argument("page_number"), Some(Value::Nil));

        let query = user().for_read("with_defaults", map! { secret: "x" }, ());
        assert_eq!(kinds(&query), [ErrorKind::NoSuchInput]);
        assert_eq!(query.errors[0].path(), [Value::atom("secret")]);
        let opts = Opts::new().private_arguments(map! { secret: "x" });
        let query = user().for_read("with_defaults", (), opts);
        assert_eq!(query.get_argument("secret"), Value::from("x"));
    }

    #[test]
    fn unknown_inputs() {
        let args = map! { id: ID, unknown: 1, ("other"): 2, ("_ignored"): 3 };
        let query = user().for_read("by_id", args.clone(), ());
        assert_eq!(kinds(&query), [ErrorKind::NoSuchInput; 2]);
        let query = user().for_read(
            "by_id",
            args.clone(),
            Opts::new().skip_unknown_inputs(ash::resource::Accept::All),
        );
        assert_eq!(kinds(&query), []);
        assert!(query.params.has_name("unknown"));
        let query = user().for_read("by_id", args, Opts::new().skip_unknown_inputs(["unknown"]));
        assert_eq!(kinds(&query), [ErrorKind::NoSuchInput]);
    }

    #[test]
    fn unknown_actions() {
        let query = user().for_read("bananas", (), ());
        assert_eq!(kinds(&query), [ErrorKind::NoSuchAction]);
    }

    #[test]
    fn filters_that_need_an_actor() {
        let query = user().for_read("mine", (), ());
        assert_eq!(kinds(&query), [ErrorKind::ReadActionRequiresActor]);
        let query = user().for_read("mine", (), Opts::new().actor(map! { id: ID }));
        assert_eq!(kinds(&query), []);
        assert_eq!(filter_step(&query), format!("id == \"{ID}\""));
    }

    #[test]
    fn options_are_kept() {
        let opts = Opts::new()
            .actor("someone")
            .authorize(false)
            .tenant("org")
            .timeout(10)
            .context(map! { shared: map! { key: 1 }, other: 2 })
            .load(["greeting"]);
        let query = user().for_read("read", (), opts);
        assert_eq!(kinds(&query), []);
        assert_eq!(query.private.actor, Some(Value::from("someone")));
        assert_eq!(query.private.authorize, Some(false));
        assert_eq!(query.tenant, Some(Value::from("org")));
        assert_eq!(query.timeout, Some(10));
        // What is shared is available at the top level, too.
        assert_eq!(query.context.get_atom("key"), Some(&Value::from(1)));
        assert_eq!(query.context.get_atom("other"), Some(&Value::from(2)));
        assert!(query.loading(&["greeting"]));
        assert_eq!(query.domain, Some(*DOMAIN));
    }

    #[test]
    fn arguments_can_be_set_before_the_action() {
        let query = user().set_argument("id", ID.to_uppercase()).for_read("by_id", (), ());
        assert_eq!(kinds(&query), []);
        assert_eq!(query.get_argument("id"), Value::from(ID));
        let query = query.delete_argument("id");
        assert_eq!(query.fetch_argument("id"), None);
    }

    /// Preparations and validations record that they ran in the context.
    fn trace(name: &'static str) -> impl Fn(Query, &Context) -> Query + Send + Sync + 'static {
        move |query, _| {
            let mut trace =
                query.context.get_atom("trace").cloned().unwrap_or_default().wrap_list();
            trace.push(name.into());
            query.put_context("trace", trace)
        }
    }

    #[test]
    fn preparations_and_validations_run_in_order() {
        let only_short = validation_fn(|subject, _| match subject.get_argument("text").as_str() {
            Some(text) if text.len() > 3 => Err(AshError::from(kw! {
                field: Atom::new("text"),
                message: "is too long, at most %{max}",
                max: 3,
            })),
            _ => Ok(()),
        });
        let never = validation_fn(|_, _| Err("never".into()));
        let resource = dsl("QueryPrepared")
            .add(Attribute::uuid_primary_key("id"))
            .add(PreparationDef::new(preparation_fn(trace("global"))))
            .add(PreparationDef {
                on: vec![ActionType::Action],
                ..PreparationDef::new(preparation_fn(trace("generic")))
            })
            .add(ValidationDef {
                on: vec![ActionType::Read],
                message: Some("overridden".into()),
                ..ValidationDef::new(only_short.clone())
            })
            .add(Action::read("read").tap(|action| {
                action.arguments = vec![Argument::new("text", "string")];
                action.steps = vec![
                    ActionStep::Preparation(PreparationDef::new(preparation_fn(trace("first")))),
                    ActionStep::Preparation(PreparationDef {
                        where_: vec![never],
                        ..PreparationDef::new(preparation_fn(trace("skipped")))
                    }),
                    ActionStep::Validation(ValidationDef::new(only_short)),
                    ActionStep::Preparation(PreparationDef {
                        only_when_valid: true,
                        ..PreparationDef::new(preparation_fn(trace("valid")))
                    }),
                ];
            }))
            .build()
            .unwrap();
        let trace = |query: &Query| query.context.get_atom("trace").cloned().unwrap();

        let query = Query::new(resource).for_read("read", map! { text: "abc" }, ());
        assert_eq!(kinds(&query), []);
        assert_eq!(trace(&query), list!["global", "first", "valid"]);

        let query = Query::new(resource).for_read("read", map! { text: "abcd" }, ());
        assert_eq!(trace(&query), list!["global", "first"]);
        let messages: Vec<&str> = query.errors.iter().filter_map(|e| e.get_message()).collect();
        assert_eq!(messages, ["overridden", "is too long, at most %{max}"]);
        assert_eq!(query.errors[1].data().vars.get("max"), Some(&Value::from(3)));
        assert_eq!(query.errors[1].kind(), ErrorKind::InvalidQueryArgument);
    }

    #[test]
    fn validations_can_run_before_the_action() {
        let resource = dsl("QueryValidatedLate")
            .add(Attribute::uuid_primary_key("id"))
            .add(Action::read("read").tap(|action| {
                action.steps = vec![ActionStep::Validation(ValidationDef {
                    before_action: true,
                    ..ValidationDef::new(validation_fn(|_, _| Err("late".into())))
                })];
            }))
            .build()
            .unwrap();
        let query = Query::new(resource).for_read("read", (), ());
        assert!(query.valid);
        let query = (query.before_action[0].clone())(query).subject;
        assert_eq!(query.errors[0].message_text(), "late");
    }
}

mod parts {
    use super::*;

    #[test]
    fn base_filter_and_default_context() {
        let resource = dsl("QueryArchived")
            .add(Attribute::uuid_primary_key("id"))
            .add(public("archived", "boolean"))
            .tap(|dsl| {
                dsl.base_filter = Some(expr!(archived == false));
                dsl.default_context = map! { data_layer: map! { table: "x" } };
            })
            .build()
            .unwrap();
        let query = Query::new(resource);
        assert_eq!(filter_step(&query), "archived == false");
        assert!(query.context.has_name("data_layer"));
        assert!(Query::without_base_filter(resource).filter.is_none());
        let query = query.filter(expr!(is_nil(id))).unset(&[QueryPart::Filter]);
        assert_eq!(filter_step(&query), "archived == false");
    }

    #[test]
    fn filters_are_combined() {
        let query = user().filter(expr!(name == "a")).filter(kw! { email: "b" });
        assert_eq!(kinds(&query), []);
        let expr = query.filter.unwrap().expression.unwrap();
        assert!(matches!(expr, Expr::Bool(ash::expr::BoolOp::And, _, _)), "{expr:?}");
        assert!(user().filter(expr!(true)).filter.is_none());
        assert!(user().filter(expr!(nil)).filter.is_none());

        let query = user().filter(kw! { nope: 1 });
        assert_eq!(query.errors[0].path(), [Value::atom("filter")]);
        assert!(!user().filter_input(map! { ("nope"): 1 }).valid);
        assert!(user().filter_input(map! { ("name"): "x" }).valid);
    }

    #[test]
    fn sorts_are_appended_or_prepended() {
        let names = |query: &Query| -> Vec<String> {
            query
                .sort
                .iter()
                .map(|item| format!("{} {}", item.field.name(), item.order.as_str()))
                .collect()
        };
        let query = user().sort("name").sort([("email", SortOrder::Desc)]).sort_first("-id");
        assert_eq!(names(&query), ["id desc", "name asc", "email desc"]);
        assert_eq!(names(&query.clone().default_sort("name")), names(&query));
        assert_eq!(names(&user().default_sort("name")), ["name asc"]);
        let several = [("name", SortOrder::Desc), ("email", SortOrder::Asc)];
        assert_eq!(names(&user().default_sort(several)), ["name desc", "email asc"]);
        let build = |options: Keyword| names(&Query::build(*USER, &options));
        assert_eq!(build(kw! { default_sort: atom!("name") }), ["name asc"]);
        assert_eq!(build(kw! { sort: atom!("email"), default_sort: atom!("name") }), ["email asc"]);

        let query = user().sort("id").sort_input("-name").sort_input_first("best_friend_id");
        assert_eq!(names(&query), ["best_friend_id asc", "id asc", "name desc"]);
        assert_eq!(query.sort_input_indices, [0, 2]);
        assert_eq!(query.clone().sort_first("email").sort_input_indices, [1, 3]);
        let first = ["email", "name"];
        let trusted = query.clone().sort_first(first);
        assert_eq!(names(&trusted)[..3], ["email asc", "name asc", "best_friend_id asc"]);
        assert_eq!(trusted.sort_input_indices, [2, 4]);
        assert_eq!(query.sort_input_first(first).sort_input_indices, [0, 1, 2, 4]);
        assert!(!user().sort_input("nope").valid);
        assert!(!user().sort("nope").valid);
    }

    #[test]
    fn anonymous_calculations_in_sorts_get_unique_names() {
        let calculation =
            |expr| (ash::expr::calc(expr, Some("string".into())).unwrap(), SortOrder::Asc);
        let query = user().sort([calculation(expr!(name <> "a")), calculation(expr!(name <> "b"))]);
        let names: Vec<Atom> = query.sort.iter().map(|item| item.field.name()).collect();
        assert_eq!(names, ["__calc__0", "__calc__1"]);
    }

    #[test]
    fn selecting() {
        assert_eq!(select(&user().select(&["name"])), ["id", "name"]);
        assert_eq!(select(&user().select(&["name"]).select(&["email"])), ["email", "id", "name"]);
        let query = user().ensure_selected(&["notes"]);
        assert_eq!(select(&query), ["best_friend_id", "email", "id", "name", "notes"]);
        assert_eq!(select(&user().deselect(&["name"])), ["best_friend_id", "email", "id"]);
        assert_eq!(select(&user().select(&["name"]).deselect(&["name", "id"])), ["id"]);
        assert!(user().deselect(&[]).select.is_none());

        assert!(user().selecting("name"));
        assert!(!user().selecting("notes"));
        assert!(!user().select(&["email"]).selecting("name"));
        assert!(user().select(&["email"]).selecting("id"));

        let query = user().select(&["nope"]);
        assert_eq!(kinds(&query), [ErrorKind::NoSuchQueryAttribute]);
    }

    #[test]
    fn invalid_pages() {
        let page = PageOpts::new().offset(1).after("x");
        let query = user().page(page);
        assert_eq!(kinds(&query), [ErrorKind::InvalidPage]);
        assert_eq!(query.errors[0].path(), [Value::atom("page")]);
        assert!(!user().page(PageOpts::new().limit(0)).valid);
        assert_eq!(user().page(false).page, Some(PageOpts::disabled()));
    }

    #[test]
    fn errors_are_converted() {
        let query = user().add_error(kw! { fields: list![], message: "no" });
        assert_eq!(kinds(&query), [ErrorKind::InvalidQuery]);
        let query = user()
            .add_error_at(kw! { field: Atom::new("x"), message: "%{a}", a: 1 }, &["at".into()]);
        assert_eq!(kinds(&query), [ErrorKind::InvalidQueryArgument]);
        assert_eq!(query.errors[0].data().vars.get("a"), Some(&Value::from(1)));
        assert_eq!(query.errors[0].path(), [Value::from("at")]);
        let error = query.to_error().unwrap();
        assert_eq!(error.class(), ErrorClass::Invalid);
        assert!(user().to_error().is_none());
    }

    #[test]
    fn building_from_options() {
        let options = kw! {
            filter: map! { name: "fred" },
            sort: kw! { name: Atom::new("desc") },
            load: list![Atom::new("greeting"), kw! { friends_of: list![Atom::new("name")] }],
            limit: 10,
            offset: 5,
            select: Atom::new("name"),
            distinct: Atom::new("name"),
            context: map! { key: 1 },
            calculate: Value::tuple([
                Value::atom("x"),
                Value::atom("string"),
                Value::expr(expr!(name)),
            ]),
            aggregate: Value::tuple(["friends", "count", "friends_of"].map(Atom::new)),
        };
        let query = Query::build(*USER, &options);
        assert_eq!(kinds(&query), []);
        assert_eq!((query.limit, query.offset), (Some(10), 5));
        assert!(query.filter.is_some() && query.distinct.is_some());
        assert_eq!(query.sort[0].order, SortOrder::Desc);
        assert!(query.loading(&["friends_of", "name"]) && query.loading(&["greeting"]));
        assert!(query.calculations.contains_key(&Value::atom("x")));
        assert!(query.aggregates.contains_key(&Value::atom("friends")));
        assert_eq!(query.context.get_atom("key"), Some(&Value::from(1)));

        assert_eq!(kinds(&Query::build(*USER, &kw! { limit: "x" })), [ErrorKind::InvalidLimit]);
        assert!(!Query::build(*USER, &kw! { nope: 1 }).valid);
    }

    #[test]
    fn hooks_run_in_the_documented_order() {
        let mark = |name: &'static str| move |query: Query| query.put_context(name, true);
        let query = user().before_action(mark("a")).before_action_first(mark("b"));
        let first = (query.before_action[0].clone())(user()).subject;
        assert!(first.context.has_name("b"));

        // The after action hook that was added last runs first.
        let keep = |count: usize| {
            move |_: &Query, records: Vec<Record>| {
                Ok(records.into_iter().take(count).collect::<Vec<_>>())
            }
        };
        let query = user().after_action(keep(2)).after_action(keep(1));
        let records = vec![Record::new(*USER); 3];
        assert_eq!((query.after_action[0])(&query, records).unwrap().value.len(), 1);
    }

    #[test]
    fn unsetting() {
        let query = user()
            .load(["best_friend", "greeting", "friend_count"])
            .sort_input("name")
            .limit(1)
            .add_error("x")
            .unset(&[QueryPart::Load, QueryPart::Sort, QueryPart::Limit, QueryPart::Errors]);
        assert_eq!(format!("{query:?}"), "#Ash.Query<resource: QueryUser>");
        assert!(query.sort_input_indices.is_empty() && query.valid);
    }

    #[test]
    fn time_travel_is_shared_with_related_reads() {
        let instant: chrono::DateTime<chrono::Utc> = "2024-01-01T00:00:00Z".parse().unwrap();
        let query = user().as_of(instant);
        assert_eq!(query.as_of, Some(ash::AsOf::Instant(instant)));
        let shared = query.context.get_atom("shared").and_then(Value::as_map).unwrap();
        assert_eq!(shared.get_atom("as_of"), Some(&Value::from(instant)));

        let given = |opts: Opts| user().for_read("read", (), opts);
        let query = given(opts! { as_of: instant });
        assert_eq!(query.as_of, Some(ash::AsOf::Instant(instant)));
        assert_eq!(query.context.get_atom("shared"), Some(&shared.clone().into()));
        assert_eq!(given(opts! { as_of: ash::AsOf::Now }).as_of, Some(ash::AsOf::Now));
        for query in [user(), given(opts! {})] {
            assert_eq!(query.as_of, None);
            assert!(!query.context.has_name("shared") && !query.context.has_name("as_of"));
        }
        // What a related query gets from its parent
        let query = user().set_context(map! { shared: map! { as_of: instant } });
        assert_eq!(query.as_of, Some(ash::AsOf::Instant(instant)));
    }
}

mod calculations {
    use super::*;

    fn arguments(query: &Query, name: &str) -> Map {
        query.calculations[&Value::atom(name)].context.arguments.clone()
    }

    #[test]
    fn arguments_are_cast_and_get_defaults() {
        let query = user().load(("shout", map! { times: "3" }));
        assert_eq!(kinds(&query), []);
        assert_eq!(arguments(&query, "shout"), map! { times: 3, suffix: "!", prefix: () });
        assert_eq!(query.calculations[0].load, Some(Atom::new("shout")));
        assert!(query.loading(&["shout"]));

        let by_string = user().load(("shout", map! { ("times"): 3, ("suffix"): () }));
        assert_eq!(arguments(&by_string, "shout").get_atom("suffix"), Some(&Value::Nil));
        assert_eq!(format!("{:?}", by_string.calculations[0].name), ":shout");
    }

    #[test]
    fn invalid_arguments() {
        let error = |args: Map| {
            let query = user().load(("shout", args));
            assert_eq!(query.errors[0].path(), [Value::atom("load")]);
            query.errors[0].clone()
        };
        assert_eq!(error(map! {}).get_message(), Some("is required"));
        assert_eq!(error(map! { times: () }).get_field(), Some(Atom::new("times")));
        assert_eq!(error(map! { times: "x" }).kind(), ErrorKind::InvalidCalculationArgument);
        assert_eq!(error(map! { times: 1, nope: 1 }).kind(), ErrorKind::NoSuchInput);
        let expr = Value::expr(expr!(name));
        assert_eq!(
            error(map! { times: 1, suffix: expr }).get_message(),
            Some("does not support expressions")
        );
    }

    #[test]
    fn expressions_as_arguments_are_typed() {
        let expr = Value::expr(expr!(name));
        let query = user().load(("shout", map! { times: 1, prefix: expr }));
        assert_eq!(kinds(&query), []);
        let arguments = arguments(&query, "shout");
        // The others are wrapped as well, so that a data layer knows all types.
        for name in ["times", "prefix"] {
            let value = arguments.get_atom(name).unwrap();
            assert!(format!("{value:?}").starts_with("type("), "{value:?}");
        }
    }

    #[test]
    fn under_another_name() {
        let query = user()
            .load_calculation_as("shout", "a", map! { times: 1 }, ())
            .load_calculation_as("shout", "b", map! { times: 2 }, ())
            .load(LoadItem::Field {
                name: Atom::new("shout"),
                args: Some(map! { times: 3 }),
                nested: LoadStatement::new(),
                query: None,
                as_: Some(Atom::new("c")),
                page: None,
            });
        assert_eq!(kinds(&query), []);
        let names: Vec<_> = query.calculations.keys().map(|name| name.to_string()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        assert!(query.calculations.values().all(|calculation| calculation.load.is_none()));
        assert!(!user().load_calculation_as("nope", "a", (), ()).valid);
    }

    #[test]
    fn ad_hoc() {
        let query =
            user().calculate("loud", "string", expr!(name <> ^arg(:end)), map! { end: "!" });
        assert_eq!(kinds(&query), []);
        let calculation = &query.calculations[&Value::from("loud")];
        assert!(calculation.load.is_none() && calculation.calc_name.is_none());
        assert_eq!(calculation.required_loads.names(), ["name"]);
        let expr = format!("{:?}", calculation.expression().unwrap());
        assert!(expr.starts_with("type(name <> \"!\", :string, "), "{expr}");
    }
}

mod loads {
    use super::*;

    #[test]
    fn relationships_with_nested_loads_are_merged() {
        let query = user()
            .load(("best_friend", ["greeting"]))
            .load(("best_friend", user().filter(expr!(name == "x")).load("friend_count")))
            .load("best_friend");
        assert_eq!(kinds(&query), []);
        let nested = query.load[&Atom::new("best_friend")].as_ref().unwrap();
        assert!(nested.loading(&["greeting"]) && nested.loading(&["friend_count"]));
        assert!(nested.filter.is_some());
        assert!(query.loading(&["best_friend"]));
        assert!(query.loading(&["best_friend", "greeting"]));
        assert!(!query.loading(&["best_friend", "best_friend"]));
        assert!(!query.loading(&["friends_of"]));
    }

    #[test]
    fn strict_loads_select_only_what_they_name() {
        let query = user().load_with(("best_friend", ["name"]), true);
        let nested = query.load[&Atom::new("best_friend")].as_ref().unwrap();
        assert_eq!(select(nested), ["id", "name"]);
        let query = user().load_with("best_friend", true);
        assert!(query.load[&Atom::new("best_friend")].as_ref().unwrap().select.is_none());
    }

    #[test]
    fn attributes_are_selected() {
        let query = user().select(&["id"]).load("name");
        assert_eq!(select(&query), ["id", "name"]);
        let query = user().load(LoadStatement(vec![LoadItem::All]));
        assert!(query.selecting("notes"));
    }

    #[test]
    fn invalid_loads() {
        let query = user().load("nope");
        assert_eq!(kinds(&query), [ErrorKind::InvalidLoad]);
        assert_eq!(query.errors[0].path(), [Value::atom("load")]);
        assert!(query.errors[0].get("load") == Some(&Value::atom("nope")));

        let query = user().load(("best_friend", ["nope"]));
        assert_eq!(query.errors[0].path(), ["load", "best_friend", "load"].map(Value::atom),);
        // Strings have nothing to load on them.
        assert_eq!(kinds(&user().load(("name", ["x"]))), [ErrorKind::InvalidLoad]);
        assert_eq!(kinds(&user().load(("name", user()))), [ErrorKind::InvalidLoad]);
    }

    #[test]
    fn aggregates() {
        let query = user().load("friend_count");
        assert_eq!(kinds(&query), []);
        let aggregate = &query.aggregates[&Value::atom("friend_count")];
        assert_eq!(aggregate.load, Some(Atom::new("friend_count")));
        assert_eq!(aggregate.type_, Some(TypeRef::from("integer")));
        assert_eq!(aggregate.default_value, Value::from(0));
        assert!(query.loading(&["friend_count"]));
    }

    #[test]
    fn unloading() {
        let query = user()
            .load(("best_friend", ["best_friend"]))
            .load(["greeting", "friend_count"])
            .load_calculation_as("greeting", "x", (), ());
        let query = query.unload(&["greeting", "friend_count"]);
        assert_eq!(query.calculations.len(), 1);
        assert!(query.aggregates.is_empty());
        let query = query.unload_path(&["best_friend", "best_friend"]);
        assert!(query.loading(&["best_friend"]) && !query.loading(&["best_friend", "best_friend"]));
        assert!(!query.unload(&["best_friend"]).loading(&["best_friend"]));
    }

    #[test]
    fn merging_queries() {
        let left = user().select(&["name"]).load("greeting").set_tenant("a");
        let right = user().select(&["email"]).load("friend_count").limit(3);
        let merged = left.merge_load(right);
        assert_eq!(merged.limit, Some(3));
        assert_eq!(merged.tenant, Some("a".into()));
        assert!(merged.loading(&["greeting"]) && merged.loading(&["friend_count"]));
        assert!(merged.selecting("name") && merged.selecting("email"));
    }

    #[test]
    fn the_domain_applies_to_nested_queries() {
        let query = user().load(("best_friend", ["best_friend"])).set_domain(*DOMAIN);
        let nested = query.load[0].as_ref().unwrap();
        assert_eq!(nested.domain, Some(*DOMAIN));
        assert_eq!(nested.load[0].as_ref().unwrap().domain, Some(*DOMAIN));
    }

    #[test]
    fn what_is_accessed() {
        use ash::query::FieldKind;
        let query = user().select(&["name"]).load(["best_friend", "greeting"]);
        let names = |kinds: &[FieldKind], public| -> Vec<String> {
            query.accessing(kinds, public).iter().map(|name| name.to_string()).collect()
        };
        assert_eq!(names(&[FieldKind::Relationship], true), ["best_friend"]);
        assert_eq!(names(&[FieldKind::Calculation], true), [""; 0]);
        assert_eq!(names(&[FieldKind::Calculation], false), ["greeting"]);
        assert_eq!(names(&FieldKind::ALL, false).len(), 4);
    }
}

mod aggregates {
    use super::*;

    fn aggregate(kind: AggregateKind, field: Option<&str>, opts: AggregateOpts) -> Query {
        let field = field.map(|field| RefField::Name(Atom::new(field)));
        user().aggregate("agg", kind, &["friends_of"], AggregateOpts { field, ..opts })
    }
    fn built(kind: AggregateKind, field: Option<&str>) -> Aggregate {
        let query = aggregate(kind, field, AggregateOpts::default());
        assert_eq!(query.errors, []);
        query.aggregates[&Value::from("agg")].clone()
    }

    #[test]
    fn types_and_defaults_by_kind() {
        let type_ = |kind, field| built(kind, field).type_.unwrap();
        assert_eq!(type_(AggregateKind::Count, None), "integer".into());
        assert_eq!(type_(AggregateKind::Exists, None), "boolean".into());
        assert_eq!(type_(AggregateKind::First, Some("name")), "string".into());
        assert_eq!(type_(AggregateKind::First, None), "uuid".into());
        assert_eq!(type_(AggregateKind::List, Some("name")), TypeRef::array("string"));
        assert_eq!(type_(AggregateKind::List, Some("greeting")), TypeRef::array("string"));
        assert_eq!(type_(AggregateKind::Max, Some("friend_count")), "integer".into());
        assert_eq!(type_(AggregateKind::Avg, Some("friend_count")), "float".into());
        assert_eq!(built(AggregateKind::Count, None).default_value, Value::from(0));
        assert_eq!(built(AggregateKind::List, Some("name")).default_value, list![]);
        assert_eq!(built(AggregateKind::Sum, Some("friend_count")).default_value, Value::Nil);
    }

    #[test]
    fn invalid_aggregates() {
        let message = |query: Query| query.errors[0].message_text();
        let avg = aggregate(AggregateKind::Avg, None, AggregateOpts::default());
        assert_eq!(message(avg), "Must provide field type for avg");
        let uniq = AggregateOpts { uniq: true, ..Default::default() };
        let max = aggregate(AggregateKind::Max, Some("name"), uniq);
        assert!(message(max).contains("do not support the `uniq?` option"));
        let limited =
            AggregateOpts { query: Some(Box::new(user().limit(1))), ..Default::default() };
        let limited = aggregate(AggregateKind::Count, None, limited);
        assert_eq!(message(limited), "Cannot set limit on aggregate query");
        let nope = aggregate(AggregateKind::First, Some("nope"), AggregateOpts::default());
        assert!(message(nope).contains("No such field"));
        let path = user().aggregate("x", AggregateKind::Count, &["nope"], ());
        assert_eq!(kinds(&path), [ErrorKind::NoSuchQueryRelationship]);
    }

    #[test]
    fn filters_can_refer_to_the_parent() {
        let opts = AggregateOpts {
            filter: Some(expr!(name == parent(name))),
            sort: Some("name".into()),
            ..Default::default()
        };
        let query = aggregate(AggregateKind::Count, None, opts);
        assert_eq!(kinds(&query), []);
        let related = query.aggregates[0].query.as_ref().unwrap();
        assert_eq!(related.action.as_ref().unwrap().name, "read");
        assert_eq!(related.sort.len(), 1);
        assert_eq!(filter_step(related), "name == parent(name)");
    }

    #[test]
    fn over_an_expression() {
        let opts = AggregateOpts {
            expr: Some(expr!(name <> "!")),
            expr_type: Some(("string".into(), Keyword::new())),
            ..Default::default()
        };
        let query = aggregate(AggregateKind::List, None, opts);
        assert_eq!(kinds(&query), []);
        let Some(RefField::Calculation(field)) = &query.aggregates[0].field else { panic!() };
        assert_eq!(field.name, Value::from("agg_expr"));
    }

    #[test]
    fn over_an_unrelated_resource() {
        let opts = AggregateOpts { resource: Some(*USER), ..Default::default() };
        let query = user().aggregate("all", AggregateKind::Count, &[], opts);
        assert_eq!(kinds(&query), []);
        let aggregate = &query.aggregates[0];
        assert!(!aggregate.related && aggregate.relationship_path.is_empty());
        assert_eq!(aggregate.read_action, Some(Atom::new("read")));
    }

    #[test]
    fn across_tenants() {
        let opts = AggregateOpts {
            multitenancy: Some(ash::resource::MultitenancyMode::Bypass),
            ..Default::default()
        };
        let query = aggregate(AggregateKind::Count, None, opts);
        let related = query.aggregates[0].query.as_ref().unwrap();
        assert_eq!(related.private.multitenancy, Some(ash::resource::MultitenancyMode::BypassAll));
    }

    static POST: LazyLock<Resource> = LazyLock::new(|| {
        let comments = |name: &str, action: Option<&str>| Relationship {
            destination_attribute: Some(Atom::new("post_id")),
            read_action: action.map(Atom::new),
            ..Relationship::has_many(name, "QueryAggComment")
        };
        dsl("QueryAggComment")
            .add(Attribute::uuid_primary_key("id"))
            .add(Attribute::new("post_id", "uuid"))
            .add(Action::read("default_read").tap(|action| action.primary = true))
            .add(Action::read("comments_read"))
            .add(Action::read("explicit_read"))
            .build()
            .unwrap();
        let count = |name: &str, path: &str, read_action: Option<&str>| AggregateDef {
            read_action: read_action.map(Atom::new),
            ..AggregateDef::new(
                name,
                AggregateKind::Count,
                AggregateTarget::Relationship(vec![Atom::new(path)]),
            )
        };
        dsl("QueryAggPost")
            .add(Attribute::uuid_primary_key("id"))
            .add(comments("comments", Some("comments_read")))
            .add(comments("default_comments", None))
            .add(count("comment_count", "comments", None))
            .add(count("default_count", "default_comments", None))
            .add(count("explicit_count", "comments", Some("explicit_read")))
            .build()
            .unwrap()
    });

    #[test]
    fn read_actions_come_from_the_aggregate_or_the_last_relationship() {
        let query = Query::new(*POST).load(["comment_count", "default_count", "explicit_count"]);
        assert_eq!(kinds(&query), []);
        let actions: Vec<(Option<Atom>, Option<Atom>)> = query
            .aggregates
            .values()
            .map(|aggregate| {
                let query = aggregate.query.as_ref().unwrap();
                (aggregate.read_action, query.action.as_ref().map(|action| action.name))
            })
            .collect();
        let same = |name| (Some(Atom::new(name)), Some(Atom::new(name)));
        assert_eq!(actions, [same("comments_read"), (None, None), same("explicit_read")]);
    }
}

mod reasoning {
    use super::*;

    #[test]
    fn subsets() {
        let query = user().filter(expr!(name == "a"));
        assert!(query.is_subset_of(expr!(name in ["a", "b"])).unwrap());
        assert!(!query.is_superset_of(expr!(name in ["a", "b"])).unwrap());
        assert!(query.is_equivalent_to(expr!(name == "a")).unwrap());
        assert_eq!(query.superset_of(expr!(name == "b")).unwrap(), Some(false));
        assert_eq!(query.subset_of(expr!(email == "b")).unwrap(), None);
        assert!(user().is_superset_of(expr!(name == "a")).unwrap());
    }
}

mod data_layer_queries {
    use super::*;

    #[test]
    fn everything_is_applied_in_order() {
        let query = user()
            .filter(expr!(name == "a"))
            .sort("name")
            .distinct("name")
            .distinct_sort("id")
            .limit(1)
            .offset(2)
            .select(&["name"])
            .lock("for_update")
            .load("friend_count");
        let calculation =
            QueryCalculation::from_expr("x", expr!(1), Some("integer".into()), kw! {}).unwrap();
        let opts = DataLayerQueryOpts {
            calculations: vec![(calculation, expr!(1))],
            ..Default::default()
        };
        assert_eq!(
            query.data_layer_query_with(opts).unwrap().take::<Steps>(),
            [
                "from QueryUser",
                "select [:id, :name]",
                "sort name",
                "distinct_sort 1",
                "aggregates 1",
                "filter name == \"a\"",
                "calculations \"x\"",
                "distinct 1",
                "limit 1",
                "offset 2",
                "lock ForUpdate",
            ]
        );
    }

    #[test]
    fn invalid_queries_have_none() {
        let error = user().load("nope").data_layer_query().err().unwrap();
        assert!(error.is_class() && error.has_kind(ErrorKind::InvalidLoad));

        let query = user().authorize_results(|_, records| Ok(records));
        let error = query.data_layer_query().err().unwrap();
        assert_eq!(error.kind(), ErrorKind::AssumptionFailed);
        let opts = DataLayerQueryOpts { runs_authorize_results: true, ..Default::default() };
        assert!(query.data_layer_query_with(opts).is_ok());

        let range = ash::value::Range::default();
        let error = user().as_of(range).data_layer_query().err().unwrap();
        assert_eq!(error.kind(), ErrorKind::AsOfNotAnInstant);
    }

    #[test]
    fn context_multitenancy_uses_the_converted_tenant() {
        let resource = dsl("QueryTenants")
            .add(Attribute::uuid_primary_key("id"))
            .tap(|dsl| {
                dsl.multitenancy = Some(Multitenancy {
                    strategy: MultitenancyStrategy::Context,
                    ..Default::default()
                });
            })
            .build()
            .unwrap();
        let query = Query::new(resource).set_tenant("org_1");
        assert!(steps(&query).contains(&"tenant \"org_1\"".to_string()));
        assert!(!steps(&user().set_tenant("org_1")).iter().any(|step| step.contains("tenant")));
    }

    #[test]
    fn actions_can_modify_the_query() {
        let resource = dsl("QueryModified")
            .add(Attribute::uuid_primary_key("id"))
            .add(Action::read("read").tap(|action| {
                action.modify_query = Some(Arc::new(|_, query| Ok(step(query, "mine".into())?)));
            }))
            .build()
            .unwrap();
        let query = Query::new(resource).for_read("read", (), ());
        assert_eq!(steps(&query).last().unwrap(), "mine");
        let opts = DataLayerQueryOpts { skip_modify_query: true, ..Default::default() };
        let without: Steps = query.data_layer_query_with(opts).unwrap().take();
        assert_ne!(without.last().unwrap(), "mine");
    }

    #[test]
    fn combinations() {
        let calculation =
            |value: i32| ash::expr::calc(value.into(), Some("integer".into())).unwrap();
        let query = user()
            .combination_of(vec![
                Combination::base()
                    .filter(expr!(name == "fred"))
                    .select(&["name"])
                    .calculate("rank", calculation(1)),
                Combination::union()
                    .filter(expr!(name == "alice"))
                    .select(&["name"])
                    .calculate("rank", calculation(2))
                    .limit(1),
            ])
            .limit(5);
        assert_eq!(
            steps(&query)[..3],
            [
                "base (from QueryUser; select [:id, :name]; sort ; filter name == \"fred\"; \
                 calculations :rank; offset 0)",
                "union (from QueryUser; select [:id, :name]; sort ; filter name == \"alice\"; \
                 calculations :rank; limit 1; offset 0)",
                "fieldset [:id, :name, :rank]",
            ]
        );
        let invalid = user().combination_of(vec![Combination::base().sort("nope")]);
        assert!(invalid.data_layer_query().is_err());
    }
}

/// Queries that are run.
mod running {
    use super::*;
    use ash::seed::seed;

    domain! {
        pub QueryRunDomain;
        resources { allow_unregistered? true }
    }
    resource! {
        pub QueryRunAuthor, domain: QueryRunDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :tags, {:array, :string}, public?: true
        }
        relationships {
            belongs_to :best_friend, QueryRunAuthor
            has_many :posts, QueryRunPost {
                destination_attribute :author_id
                read_action :unsorted
                default_sort [score: :desc]
            }
            has_many :sorted_posts, QueryRunPost {
                destination_attribute :author_id
                default_sort [score: :desc]
            }
            has_many :good_posts, QueryRunPost {
                destination_attribute :author_id
                read_action :good
                read_action_arguments %{min: 5}
            }
            has_many :all_posts, QueryRunPost, destination_attribute: :author_id
            has_many :friends, QueryRunAuthor {
                destination_attribute :best_friend_id
                read_action :all
            }
        }
        calculations { calculate :loud_name, :string, expr(name <> "!") }
        aggregates {
            count :good_count, :good_posts
            count :really_good_count, :good_posts { read_action :read }
            count :friend_count, :friends
            count :good_count_of_friends, [:friends, :good_posts]
            count :count_of_friends, [:friends, :all_posts]
            count :read_count_of_friends, [:friends, :good_posts] { read_action :read }
        }
        actions { defaults [:read]  read :all }
    }
    resource! {
        pub QueryRunPost, domain: QueryRunDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :score, :integer, public?: true
        }
        relationships { belongs_to :author, QueryRunAuthor }
        actions {
            read :read { primary? true  prepare build(default_sort: [title: :asc]) }
            read :unsorted
            read :good {
                argument :min, :integer, default: 3
                filter expr(score >= ^arg(:min))
            }
        }
    }
    fn author(input: Map) -> Record {
        seed(QueryRunAuthor, input, ()).unwrap()
    }
    fn posts(scores: &[(&str, i32)]) -> Value {
        let post = |(title, score): &(&str, i32)| map! { title: *title, score: *score };
        Value::from(scores.iter().map(post).collect::<Vec<_>>())
    }
    fn authors() -> Query {
        Query::new(QueryRunAuthor::resource())
    }
    fn titles(records: &[Record]) -> Vec<String> {
        records.iter().map(|record| record.value("title").to_string()).collect()
    }

    #[test]
    fn default_sorts() {
        let author = author(map! { posts: posts(&[("b", 1), ("a", 2), ("c", 3)]) });
        let query = || Query::new(QueryRunPost::resource());
        assert_eq!(titles(&ash::read(query(), ()).unwrap()), ["a", "b", "c"]);
        let sorted = ash::read(query().sort("-score"), ()).unwrap();
        assert_eq!(titles(&sorted), ["c", "a", "b"]);

        let loaded = ash::load(author.clone(), ["posts", "sorted_posts"], ()).unwrap();
        assert_eq!(titles(&loaded.related_list("posts")), ["c", "a", "b"]);
        // The default of the read action comes first.
        assert_eq!(titles(&loaded.related_list("sorted_posts")), ["a", "b", "c"]);
        let loaded = ash::load(author, ("posts", query().sort("title")), ()).unwrap();
        assert_eq!(titles(&loaded.related_list("posts")), ["a", "b", "c"]);
    }

    #[test]
    fn aggregates_use_read_actions_and_their_arguments() {
        author(map! { posts: posts(&[("a", 1), ("b", 4), ("c", 6)]) });
        let count = |opts: AggregateOpts| {
            let query = authors().aggregate("count", AggregateKind::Count, &["posts"], opts);
            let author = ash::read_one(query, ()).unwrap().unwrap();
            author.aggregates.get(&"count".into()).cloned().unwrap()
        };
        assert_eq!(count(AggregateOpts::default()), 3.into());
        let read_action = Some(Atom::new("good"));
        assert_eq!(count(AggregateOpts { read_action, ..Default::default() }), 2.into());
        let filter = Some(expr!(score < 6));
        assert_eq!(count(AggregateOpts { filter, read_action, ..Default::default() }), 1.into());

        let load =
            ["friend_count", "good_count_of_friends", "count_of_friends", "read_count_of_friends"];
        let friends = authors().load(load);
        let actions: Vec<Option<Atom>> = friends
            .aggregates
            .values()
            .map(|aggregate| {
                let action = aggregate.query.as_ref().and_then(|query| query.action.as_ref());
                assert_eq!(action.map(|action| action.name), aggregate.read_action);
                aggregate.read_action
            })
            .collect();
        // The action of the last relationship counts
        let expected = [Some(atom!("all")), Some(atom!("good")), None, Some(atom!("read"))];
        assert_eq!(actions, expected);
        let friend = author(map! { name: "friend" });
        let author = ash::read_one(authors().filter(expr!(is_nil(name))), ()).unwrap().unwrap();
        ash::seed::update(&author, map! { best_friend_id: friend["id"].clone() }, ()).unwrap();
        let friend = ash::load(friend, load, ()).unwrap();
        assert_eq!(load.map(|name| friend.value(name)), [1, 1, 3, 3].map(Value::from));

        let authors = || authors().filter(expr!(is_nil(name)));
        let load = ["good_count", "really_good_count"];
        let author = ash::read_one(authors().load(load), ()).unwrap().unwrap();
        assert_eq!(author["good_count"], 1.into());
        assert_eq!(author["really_good_count"], 3.into());
    }

    #[test]
    fn aggregates_of_lists() {
        let friend = author(map! { name: "friend", tags: list!["a", "b"] });
        author(map! { name: "a", best_friend: friend });
        let field = Some(RefField::Name(Atom::new("tags")));
        let opts = AggregateOpts { field, ..Default::default() };
        let query = authors()
            .aggregate("tags", AggregateKind::First, &["best_friend"], opts)
            .filter(expr!(name == "a"));
        let author = ash::read_one(query, ()).unwrap().unwrap();
        assert_eq!(author.aggregates.get(&"tags".into()), Some(&list!["a", "b"]));
    }

    #[test]
    fn applied_to_records_in_memory() {
        let records: Vec<Record> = [("a", 3), ("b", 1), ("c", 2), ("c", 1), ("d", 9)]
            .into_iter()
            .map(|(title, score)| {
                seed(QueryRunPost, map! { title: title, score: score }, ()).unwrap()
            })
            .collect();
        let query = Query::new(QueryRunPost::resource())
            .filter(expr!(score < 5))
            .distinct("title")
            .distinct_sort("score")
            .sort([("title", SortOrder::Desc)])
            .limit(2);
        let result = query.apply_to(records.clone(), ()).unwrap();
        let found: Vec<(String, Value)> =
            result.iter().map(|r| (r["title"].to_string(), r["score"].clone())).collect();
        assert_eq!(found, [("c".into(), 1.into()), ("b".into(), 1.into())]);
        let rest = query.offset(2).apply_to(records, ()).unwrap();
        assert_eq!(titles(&rest), ["a"]);

        let author = author(map! { name: "x" });
        let loaded = authors().load("loud_name").apply_to(vec![author], ()).unwrap();
        assert_eq!(loaded[0]["loud_name"], "x!".into());
        let failed = authors().load("nope").apply_to(vec![], ());
        assert!(failed.is_err() || failed.unwrap().is_empty());
    }

    #[test]
    fn results_can_be_set() {
        let record = Record::build(QueryRunPost::resource(), map! { title: "set" });
        let query = Query::new(QueryRunPost::resource()).set_result(Ok(vec![record]));
        assert_eq!(titles(&ash::read(query.clone(), ()).unwrap()), ["set"]);
        assert!(ash::read(query.clear_result(), ()).unwrap().is_empty());
        let failed = Query::new(QueryRunPost::resource()).set_result(Err("no".into()));
        assert!(ash::read(failed, ()).unwrap_err().to_string().contains("no"));
    }

    #[test]
    fn invalid_queries_fail_when_they_are_read() {
        let error = ash::read(authors().load("nope"), ()).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Invalid);
        assert!(error.to_string().contains(":nope is not a valid load"), "{error}");
        let error = ash::read(authors().for_read("nope", (), ()), ()).unwrap_err();
        assert!(error.has_kind(ErrorKind::NoSuchAction));
    }
}
