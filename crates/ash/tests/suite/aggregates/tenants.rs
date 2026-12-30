//! Aggregates of resources that belong to a tenant.

use super::*;
use crate::support::id;
use ash::CalculationContext;
use ash::actions::read::{CalcScope, add_aggregate_context};
use ash::query::{Aggregate, Combination};
use ash::resource::calculation::Calculation;
use ash::sort::SortOrder::Desc;

domain! { pub AggTenantDomain; resources { allow_unregistered? true } }
domain! {
    pub AggTenantAlwaysDomain;
    resources { allow_unregistered? true }
    authorization { authorize :always }
}

/// Uses an aggregate for actors who count notes only.
struct NotesForActor;
impl Calculation for NotesForActor {
    fn has_expression(&self) -> bool {
        true
    }
    fn expression(&self, context: &CalculationContext) -> Expr {
        match context.base.actor().field("counts_notes?") {
            Value::Bool(true) => expr!(notes_count),
            Value::Bool(false) => 0.into(),
            _ => panic!("the actor is needed"),
        }
    }
}
/// Has no expression, but loads the aggregate it returns.
struct NotesCount;
impl Calculation for NotesCount {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        "notes_count".into()
    }
    fn calculate(&self, orgs: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        Ok(Some(orgs.iter().map(|org| org.value("notes_count")).collect()))
    }
}

resource! {
    pub AggTenantGroup, domain: AggTenantDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: [:name]]  read :bypass_all_read { multitenancy :bypass_all } }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { has_many :orgs, AggTenantOrg, destination_attribute: :group_id, public?: true }
    aggregates {
        sum :total_notes, :orgs, :notes_count, public?: true
        sum :total_global_notes, :orgs, :global_notes_count, public?: true
        sum :total_allow_global, :orgs, :allow_global_count, public?: true
        sum :total_inner_bypass, :orgs, :bypass_count, public?: true
        count :orgs_with_notes, :orgs, public?: true, filter: expr(notes_count > 0)
        first :org_with_most_notes, :orgs, :name, public?: true, sort: [notes_count: :desc]
        sum :total_notes_calc, :orgs, :notes_calc, public?: true
        first :org_with_most_notes_calc, :orgs, :name, public?: true, sort: [notes_calc: :desc]
        sum :total_notes_for_actor, :orgs, :notes_for_actor, public?: true
        first :org_with_most_notes_for_actor, :orgs, :name, public?: true,
            sort: [notes_for_actor: :desc]
    }
    calculations {
        calculate :total_notes_twice, :integer, expr(total_notes * 2), public?: true
        calculate :total_notes_for_actor_twice, :integer, expr(total_notes_for_actor * 2),
            public?: true
    }
}
resource! {
    pub AggTenantOrg, domain: AggTenantDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: [:name, :group_id]] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships {
        belongs_to :group, AggTenantGroup, public?: true
        has_many :notes, AggTenantNote, destination_attribute: :org_id, public?: true
        has_many :global_notes, AggGlobalNote, destination_attribute: :org_id, public?: true
    }
    aggregates {
        count :notes_count, :notes, public?: true
        count :global_notes_count, :global_notes, public?: true
        count :allow_global_count, :notes, public?: true, read_action: :allow_global_read
        count :bypass_count, :notes, public?: true, multitenancy: :bypass
    }
    calculations {
        calculate :notes_calc, :integer, expr(notes_count + 0), public?: true
        calculate :inline_notes_calc, :integer, expr(count(notes)), public?: true
        calculate :nested_notes_calc, :integer, expr(notes_calc + 0), public?: true
        calculate :module_notes_calc, :integer, NotesCount, public?: true
        calculate :notes_calc_with_argument, :integer, expr(notes_count + ^arg(:add)) {
            public? true
            argument :add, :integer, allow_nil?: false
        }
        calculate :untenanted_calc, :integer,
            expr(global_notes_count + allow_global_count + bypass_count), public?: true
        calculate :notes_for_actor, :integer, NotesForActor, public?: true
        calculate :notes_for_actor_calc, :integer, expr(notes_for_actor + 0), public?: true
    }
}
resource! {
    pub AggTenantNote, domain: AggTenantDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id }
    actions {
        defaults [:read, create: [:org_id]]
        read :allow_global_read { multitenancy :allow_global }
    }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :org, AggTenantOrg, public?: true, allow_nil?: false }
}
resource! {
    pub AggGlobalNote, domain: AggTenantDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id  global? true }
    actions { defaults [:read, create: [:org_id]] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :org, AggTenantOrg, public?: true, allow_nil?: false }
}
resource! {
    pub AggReply, domain: AggTenantAlwaysDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: [:topic_id]] }
    attributes { uuid_primary_key :id  attribute :topic_id, :uuid, public?: true }
}
resource! {
    pub AggTopic, domain: AggTenantAlwaysDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :tenant_id }
    actions { defaults [:read, create: []] }
    attributes { uuid_primary_key :id  attribute :tenant_id, :string, public?: true }
    relationships { has_many :replies, AggReply, destination_attribute: :topic_id, public?: true }
    aggregates { count :replies_count, :replies, public?: true }
    calculations { calculate :replies_calc, :integer, expr(replies_count + 0), public?: true }
}

/// A group with an org, whose tenant has a note.
struct Setup {
    group: Value,
    org: Value,
}
impl Setup {
    fn new() -> Self {
        let group = id(&create(AggTenantGroup::resource(), map! { name: "group" }));
        let org = org("org", &group, 1);
        let opts = opts! { tenant: org.clone() };
        ash::create_input(AggGlobalNote::resource(), map! { org_id: org.clone() }, opts).unwrap();
        Setup { group, org }
    }
    fn group(&self) -> Query {
        AggTenantGroup::query().filter(expr!(id == ^self.group.clone()))
    }
    fn org(&self) -> Query {
        AggTenantOrg::query().filter(expr!(id == ^self.org.clone()))
    }
    fn tenant(&self) -> Opts {
        opts! { tenant: self.org.clone() }
    }
    /// Reads a single record in the tenant of the org.
    fn read(&self, query: Query) -> Record {
        ash::read_one(query, self.tenant()).unwrap().unwrap()
    }
    /// The query works in the tenant only, and without it fails for each of the paths.
    #[track_caller]
    fn requires_tenant(&self, query: Query, paths: &[&[&str]]) -> Record {
        assert_eq!(missing_tenants(ash::read(query.clone(), ())), paths);
        self.read(query)
    }
}
fn org(name: &str, group: &Value, notes: usize) -> Value {
    let input = map! { name: name, group_id: group.clone() };
    let org = id(&create(AggTenantOrg::resource(), input));
    for _ in 0..notes {
        let opts = opts! { tenant: org.clone() };
        ash::create_input(AggTenantNote::resource(), map! { org_id: org.clone() }, opts).unwrap();
    }
    org
}
/// The paths of the errors about a missing tenant. They start with the name of what was asked for.
#[track_caller]
fn missing_tenants<T: std::fmt::Debug>(result: Result<T>) -> Vec<Vec<String>> {
    let error = result.unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
    let path = |error: &AshError| {
        assert_eq!(error.kind(), ErrorKind::TenantRequired, "{error}");
        error.path().iter().map(Value::to_string).collect()
    };
    error.errors().iter().map(path).collect()
}
fn first_path<T: std::fmt::Debug>(result: Result<T>) -> Vec<String> {
    missing_tenants(result).remove(0)
}
fn with_tenant(tenant: &Value, options: AggregateOpts) -> AggregateOpts {
    AggregateOpts { tenant: Some(tenant.clone()), ..options }
}
fn org_query(change: impl FnOnce(Query) -> Query) -> AggregateOpts {
    AggregateOpts { query: Some(Box::new(change(AggTenantOrg::query()))), ..Default::default() }
}

mod required {
    use super::*;

    #[test]
    fn to_load_aggregates() {
        let setup = Setup::new();
        let org = setup.requires_tenant(setup.org().load("notes_count"), &[&["notes_count"]]);
        assert_eq!(org["notes_count"], 1.into());
        let query = setup.group().load("total_notes");
        let group = setup.requires_tenant(query, &[&["total_notes"]]);
        assert_eq!(group["total_notes"], 1.into());
    }

    #[test]
    fn to_aggregate_aggregates() {
        let setup = Setup::new();
        let sum = |options: AggregateOpts, opts: Opts| {
            aggregate(setup.org(), AggregateKind::Sum, options, opts)
        };
        let expr = || AggregateOpts {
            expr: Some(expr!(notes_count + 0)),
            expr_type: Some(("integer".into(), kw! {})),
            ..Default::default()
        };
        for options in [of_field("notes_count"), of_field("notes_calc"), expr()] {
            assert_eq!(missing_tenants(sum(options.clone(), opts! {})), [["value"]]);
            assert_eq!(sum(options, setup.tenant()).unwrap(), 1.into());
        }
        let counted = org_query(|query| query.filter(expr!(notes_count == 1)));
        let sorted = AggregateOpts {
            field: of_field("name").field,
            ..org_query(|query| query.sort([("notes_count", Desc)]))
        };
        for (kind, options) in [(AggregateKind::Count, counted), (AggregateKind::First, sorted)] {
            let run = |opts: Opts| aggregate(setup.org(), kind.clone(), options.clone(), opts);
            assert_eq!(missing_tenants(run(opts! {})), [["value", "notes_count"]]);
            run(setup.tenant()).unwrap();
        }
    }

    #[test]
    fn to_filter_and_sort() {
        let setup = Setup::new();
        for query in [
            setup.org().filter(expr!(notes_count == 1)),
            setup.org().sort([("notes_count", Desc)]),
            setup.group().filter(expr!(total_notes == 1)),
            setup.group().sort([("total_notes", Desc)]),
            setup.org().distinct("notes_count"),
            setup.org().distinct("name").distinct_sort([("notes_count", Desc)]),
        ] {
            missing_tenants(ash::read(query.clone(), ()));
            setup.read(query);
        }
        for query in [
            setup.org().filter(expr!(notes_count == 1)),
            setup.org().sort([("notes_count", Desc)]),
            setup.group().filter(expr!(total_notes == 1)),
            setup.group().sort([("total_notes", Desc)]),
        ] {
            missing_tenants(ash::count(query.clone(), ()));
            assert_eq!(ash::count(query, setup.tenant()).unwrap(), 1);
        }
    }

    #[test]
    fn to_use_calculations() {
        let setup = Setup::new();
        for name in ["notes_calc", "inline_notes_calc", "nested_notes_calc"] {
            let query = setup.org().load(name);
            let path = first_path(ash::read(query.clone(), ()));
            assert_eq!((path.len(), path[0].as_str()), (2, name));
            assert_eq!(setup.read(query)[name], 1.into());
            let query = setup.org().sort([(name, Desc)]);
            assert_eq!(first_path(ash::read(query.clone(), ()))[0], name);
            setup.read(query);
        }
        let name = "notes_calc_with_argument";
        let query = setup.org().load(LoadStatement::from([(name, map! { add: 1 })]));
        let org = setup.requires_tenant(query, &[&[name, "notes_count"]]);
        assert_eq!(org[name], 2.into());
        let query = setup.org().calculate("c", "integer", expr!(notes_count + 0), ());
        let org = setup.requires_tenant(query, &[&["c", "notes_count"]]);
        assert_eq!(org.calculations.get_name("c"), Some(&1.into()));
        let query = setup.group().load("total_notes_twice");
        let group = setup.requires_tenant(query, &[&["total_notes_twice", "total_notes"]]);
        assert_eq!(group["total_notes_twice"], 2.into());
        for (name, value) in
            [("total_notes_calc", Value::from(1)), ("org_with_most_notes_calc", "org".into())]
        {
            let query = setup.group().load(name);
            assert_eq!(first_path(ash::read(query.clone(), ()))[0], name);
            assert_eq!(setup.read(query)[name], value);
        }
    }

    #[test]
    fn to_combine_queries() {
        let setup = Setup::new();
        let filter = || expr!(id == ^setup.org.clone());
        let base = || Combination::base().filter(filter());
        let calculation = ash::expr::calc(expr!(notes_count), Some("integer".into())).unwrap();
        for combination in [
            Combination::base().filter(filter().and(expr!(notes_count == 1))),
            base().sort([("notes_count", Desc)]),
            base().sort("notes_count"),
            base().sort("-notes_count"),
            base().calculate("notes", calculation),
        ] {
            let sorted = combination.sort.is_some();
            let query = AggTenantOrg::query().combination_of(vec![combination]);
            missing_tenants(ash::read(query.clone(), ()));
            setup.read(query.clone());
            if sorted {
                missing_tenants(ash::count(query.clone(), ()));
                assert_eq!(ash::count(query, setup.tenant()).unwrap(), 1);
            }
        }
    }
}

mod not_required {
    use super::*;

    #[test]
    fn of_aggregates_that_read_without_a_tenant() {
        let setup = Setup::new();
        for (field, stacked) in [
            ("global_notes_count", "total_global_notes"),
            ("allow_global_count", "total_allow_global"),
            ("bypass_count", "total_inner_bypass"),
        ] {
            assert_eq!(ash::sum(setup.org(), field, ()).unwrap(), 1.into());
            let group = ash::read_one(setup.group().load(stacked), ()).unwrap().unwrap();
            assert_eq!(group[stacked], 1.into());
            let filter = Expr::field(field).eq(Value::from(1));
            assert_eq!(ash::read(setup.org().filter(filter), ()).unwrap().len(), 1);
        }
        let org = ash::read_one(setup.org().load("untenanted_calc"), ()).unwrap().unwrap();
        assert_eq!(org["untenanted_calc"], 3.into());
        ash::read(setup.org().sort([("untenanted_calc", Desc)]), ()).unwrap();
        assert_eq!(ash::sum(setup.org(), "untenanted_calc", ()).unwrap(), 3.into());
    }

    #[test]
    fn by_reads_that_bypass_multitenancy() {
        let setup = Setup::new();
        for (field, value) in [
            ("total_notes", Value::from(1)),
            ("orgs_with_notes", 1.into()),
            ("org_with_most_notes", "org".into()),
            ("total_notes_twice", 2.into()),
            ("total_notes_calc", 1.into()),
            ("org_with_most_notes_calc", "org".into()),
        ] {
            let query = setup.group().for_read("bypass_all_read", (), ()).load(field);
            let group = ash::read_one(query, ()).unwrap().unwrap();
            assert_eq!(group[field], value, "{field}");
        }
    }

    #[test]
    fn of_expressions_that_do_not_use_the_aggregate_for_the_actor() {
        let setup = Setup::new();
        let opts = |counts: bool| opts! { actor: map! { "counts_notes?": counts } };
        for query in [setup.org().sort("notes_for_actor"), setup.org().load("notes_for_actor")] {
            assert_eq!(ash::count(query, opts(false)).unwrap(), 1);
        }
        for query in [
            setup.org().sort("notes_for_actor_calc"),
            setup.group().sort("total_notes_for_actor"),
            setup.group().sort("org_with_most_notes_for_actor"),
            setup.group().sort("total_notes_for_actor_twice"),
            setup.group().load("total_notes_for_actor_twice"),
        ] {
            assert_eq!(ash::read(query, opts(false)).unwrap().len(), 1);
        }

        let sorted = setup.org().sort("notes_for_actor");
        let path = [["notes_for_actor", "notes_count"]];
        assert_eq!(missing_tenants(ash::read(sorted.clone(), opts(true))), path);
        assert_eq!(missing_tenants(ash::count(sorted.clone(), opts(true))), path);
        let opts = opts(true).tenant(setup.org.clone());
        assert_eq!(ash::read(sorted.clone(), opts.clone()).unwrap().len(), 1);
        assert_eq!(ash::count(sorted, opts).unwrap(), 1);
    }

    #[test]
    fn in_a_domain_that_always_authorizes() {
        let opts = || opts! { tenant: "tenant", actor: map! { id: 1 } };
        let query = AggTopic::query;
        for query in [
            query().load("replies_calc"),
            query().filter(expr!(replies_calc == 1)),
            query().sort("replies_calc"),
            query().load("replies_count"),
            query().filter(expr!(replies_count == 1)),
            query().sort("replies_count"),
        ] {
            assert_eq!(ash::read(query, opts()).unwrap().len(), 0);
        }
        let error = ash::read(query().load("replies_calc"), opts().authorize(false)).unwrap_err();
        let kinds: Vec<_> = error.errors().iter().map(AshError::kind).collect();
        assert!(
            error.kind() == ErrorKind::DomainRequiresAuthorization
                || kinds == [ErrorKind::DomainRequiresAuthorization]
        );
    }
}

/// Aggregates can be given a tenant of their own.
mod own {
    use super::*;

    /// The value of an aggregate of the records in `query` for reads without a tenant, and in each
    /// of the tenants.
    fn values(
        query: &Query,
        kind: AggregateKind,
        path: &[&str],
        options: &AggregateOpts,
        tenants: [&Value; 2],
    ) -> Vec<Value> {
        let query = query.clone().aggregate("n", kind, path, options.clone());
        let opts =
            [opts! {}, opts! { tenant: tenants[0].clone() }, opts! { tenant: tenants[1].clone() }];
        opts.map(|opts| aggregated(&ash::read_one(query.clone(), opts).unwrap().unwrap(), "n"))
            .into()
    }

    #[test]
    fn everything_is_read_in_the_tenant_of_the_aggregate() {
        let setup = Setup::new();
        let other = org("other org", &setup.group, 2);
        let tenants = [&setup.org, &other];
        let (count, sum, first) = (AggregateKind::Count, AggregateKind::Sum, AggregateKind::First);
        let own = |options: AggregateOpts| with_tenant(&setup.org, options);

        let values =
            |query: &Query, kind: &AggregateKind, path: &[&str], options: &AggregateOpts| {
                values(query, kind.clone(), path, options, tenants)
            };
        let one = [Value::from(1), 1.into(), 1.into()];
        assert_eq!(values(&setup.org(), &count, &["notes"], &own(Default::default())), one);
        let path = ["orgs", "notes"];
        assert_eq!(values(&setup.group(), &count, &path, &own(Default::default())), one);
        let two = [Value::from(2), 2.into(), 2.into()];
        let options = with_tenant(&other, Default::default());
        assert_eq!(values(&setup.group(), &count, &path, &options), two);

        for field in ["notes_count", "notes_calc", "module_notes_calc"] {
            let options = own(of_field(field));
            assert_eq!(values(&setup.group(), &sum, &["orgs"], &options), one, "{field}");
            let all = AggTenantOrg::query().filter(expr!(group_id == ^setup.group.clone()));
            for opts in [opts! {}, opts! { tenant: other.clone() }] {
                let value = aggregate(all.clone(), AggregateKind::Sum, options.clone(), opts);
                assert_eq!(value.unwrap(), 1.into());
            }
        }
        for filter in [expr!(notes_count == 1), expr!(notes_calc == 1)] {
            let options = own(org_query(|query| query.filter(filter)));
            assert_eq!(values(&setup.group(), &count, &["orgs"], &options), one);
        }
        for field in ["notes_count", "notes_calc"] {
            let sorted = org_query(|query| query.sort([(field, Desc)]));
            let options = own(AggregateOpts { field: of_field("name").field, ..sorted });
            let names = values(&setup.group(), &first, &["orgs"], &options);
            assert_eq!(names, ["org".into(), "org".into(), "org".into()]);
        }
    }

    /// The field knows the tenant, for data layers that compute it in the query of the aggregate.
    #[test]
    fn fields_are_given_the_tenant() {
        let setup = Setup::new();
        let resource = AggTenantGroup::resource();
        let scope = CalcScope { domain: Some(AggTenantDomain::domain()), ..Default::default() };
        for field in ["notes_count", "notes_calc"] {
            let options = with_tenant(&setup.org, of_field(field));
            let path = vec![atom!("orgs")];
            let sum = Aggregate::new(resource, "n", AggregateKind::Sum, path, options).unwrap();
            let sum = add_aggregate_context(sum, Some(resource), &scope).unwrap();
            let tenant = match sum.field.unwrap() {
                RefField::Aggregate(field) => field.context.get_atom("tenant").cloned(),
                RefField::Calculation(field) => field.context.tenant.clone(),
                field => panic!("{field:?} is not resolved"),
            };
            assert_eq!(tenant.as_ref(), Some(&setup.org), "{field}");
        }
    }

    #[test]
    fn aggregates_with_different_tenants() {
        let setup = Setup::new();
        let other = org("other org", &setup.group, 2);
        let own = |tenant| with_tenant(tenant, Default::default());
        let path = &["orgs", "notes"];
        let query = setup
            .group()
            .aggregate("n", AggregateKind::Count, path, own(&setup.org))
            .aggregate("other", AggregateKind::Count, path, own(&other));
        for opts in [opts! {}, setup.tenant(), opts! { tenant: other.clone() }] {
            let group = ash::read_one(query.clone(), opts).unwrap().unwrap();
            assert_eq!(aggregated(&group, "n"), 1.into());
            assert_eq!(aggregated(&group, "other"), 2.into());
        }
    }
}
