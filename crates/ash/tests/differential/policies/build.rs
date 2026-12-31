//! Resources, checks and expressions from JSON. The counterpart of `Diff.Build` in
//! `tools/differential/policies/support.exs`.

use ash::data_layer::{self, ets::Ets, mnesia::Mnesia};
use ash::expr::{Call, Exists, Ref, RefField, Template};
use ash::load::LoadStatement;
use ash::policy::checks::{self, *};
use ash::policy::*;
use ash::prelude::*;
use ash::query::AggregateOpts;
use ash::resource::calculation::calculation_fn;
use ash::resource::change::builtins as changes;
use ash::resource::manual::{
    ManualRead, ManualReadResult, manual_create_fn, manual_destroy_fn, manual_update_fn,
};
use ash::resource::preparation::builtins::build;
use ash::resource::*;
use ash::signals::{Signal, SignalsDef, SignalsRef};
use ash::sort::{SortInput, SortInputItem, SortOrder};
use ash::{AshError, Expr, Record, Resource, ResourceRef, TypeRef, Value};
use serde_json::Value as Json;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// A case: definitions, data and requests.
pub struct World<'a> {
    pub json: &'a Json,
    pub name: &'a str,
    /// The checks that use a function, which is only the same check when it is the same function.
    functions: RefCell<HashMap<String, CheckRef>>,
}
/// Members that are missing are `null`.
pub fn items(json: &Json) -> &[Json] {
    json.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn text(json: &Json) -> &str {
    json.as_str().or_else(|| json["a"].as_str()).unwrap_or_else(|| panic!("not a name: {json}"))
}
pub fn atom(json: &Json) -> Atom {
    Atom::new(text(json))
}
pub fn opt_atom(json: &Json) -> Option<Atom> {
    (!json.is_null()).then(|| atom(json))
}
/// A name, or a list of names.
pub fn atoms(json: &Json) -> Vec<Atom> {
    match json {
        Json::Array(names) => names.iter().map(atom).collect(),
        Json::Null => vec![],
        name => vec![atom(name)],
    }
}

// --------------------------------------------------------------------------------- Custom checks

struct HasRole {
    role: Value,
}
impl SimpleCheck for HasRole {
    fn name(&self) -> Atom {
        atom!("Diff.HasRole")
    }
    fn opts(&self) -> Keyword {
        kw! { role: self.role.clone() }
    }
    fn describe(&self) -> String {
        format!("actor has role {}", self.role)
    }
    fn matches(&self, actor: &Value, _: &PolicyState) -> Result<bool> {
        Ok(actor.get_field("role") == Some(&self.role))
    }
}
struct Where {
    description: String,
    expr: Expr,
    reject: Option<Expr>,
}
impl FilterCheck for Where {
    fn name(&self) -> Atom {
        Atom::new(if self.reject.is_some() { "Diff.WhereReject" } else { "Diff.Where" })
    }
    fn opts(&self) -> Keyword {
        kw! {
            description: self.description.as_str(),
            expr: Value::expr(self.expr.clone()),
            reject: self.reject.clone().map(Value::expr),
        }
    }
    fn describe(&self) -> Option<String> {
        Some(self.description.clone())
    }
    fn filter(&self, _: &Value, _: &PolicyState) -> Result<Expr> {
        Ok(self.expr.clone())
    }
    fn reject(&self, _: &Value, _: &PolicyState) -> Result<Option<Expr>> {
        Ok(self.reject.clone())
    }
}
/// A manual check, or one that claims to be a filter but does not know it yet.
struct Sees {
    field: Atom,
    min: i64,
    strict: CheckOutcome,
    later: bool,
}
impl Check for Sees {
    fn name(&self) -> Atom {
        Atom::new(if self.later { "Diff.SeesLater" } else { "Diff.Sees" })
    }
    fn opts(&self) -> Keyword {
        kw! { field: self.field, min: self.min, strict: format!("{:?}", self.strict) }
    }
    fn check_type(&self) -> CheckType {
        if self.later { CheckType::Filter } else { CheckType::Manual }
    }
    fn describe(&self) -> String {
        let later = if self.later { "later " } else { "" };
        format!("{later}sees {} >= {}", self.field, self.min)
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(self.strict)
    }
    fn check(&self, _: &Value, all: Vec<Record>, _: &Map, _: &PolicyState) -> Result<Vec<Record>> {
        let sees =
            |record: &Record| record.value(self.field).as_int().unwrap_or(0) >= self.min as i128;
        Ok(all.into_iter().filter(sees).collect())
    }
}
struct Fails;
impl Check for Fails {
    fn name(&self) -> Atom {
        atom!("Diff.Fails")
    }
    fn describe(&self) -> String {
        "fails".into()
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Err(AshError::unknown("the check failed"))
    }
}
struct ReadEverything;
impl ManualRead for ReadEverything {
    fn read(&self, query: &Query, _: data_layer::DlQuery, _: &Context) -> Result<ManualReadResult> {
        let all = Query::new(query.resource).set_tenant(query.tenant.clone());
        Ok(ash::read(all, opts! { authorize: false })?.into_records().into())
    }
}
/// A day of 2020.
pub fn at(day: &Json) -> ash::UtcDateTime {
    let first: ash::UtcDateTime = "2020-01-01T00:00:00Z".parse().unwrap();
    first + jiff::SignedDuration::from_hours(24 * day.as_i64().expect("a day"))
}
pub fn signals() -> &'static SignalsDef {
    static SIGNALS: OnceLock<&'static SignalsDef> = OnceLock::new();
    SIGNALS.get_or_init(|| {
        SignalsDef::new("Diff.Signals")
            .signal(Signal::new("opened"))
            .signal(Signal::new("closed"))
            .build()
    })
}

fn sort_order(name: &str) -> SortOrder {
    SortOrder::parse(name).unwrap_or_else(|| panic!("no such order: {name}"))
}
pub fn sort(json: &Json) -> SortInput {
    let item = |item: &Json| SortInputItem::from((atom(&item[0]), sort_order(text(&item[1]))));
    SortInput(items(json).iter().map(item).collect())
}

impl<'a> World<'a> {
    pub fn new(json: &'a Json) -> Self {
        World { json, name: text(&json["name"]), functions: RefCell::default() }
    }
    pub fn module(&self, name: &str) -> String {
        format!("{}.{name}", self.name)
    }
    pub fn resource(&self, name: &str) -> Resource {
        Resource::lookup(self.module(name).as_str()).unwrap_or_else(|| panic!("no resource {name}"))
    }
    fn reference(&self, name: &Json) -> ResourceRef {
        ResourceRef::from(self.module(text(name)).as_str())
    }
    pub fn domain(&self) -> Domain {
        Domain::lookup(self.module("Domain").as_str()).expect("the domain is built")
    }
    fn definition(&self, resource: &str) -> &Json {
        let all = items(&self.json["resources"]);
        all.iter().find(|r| r["name"] == resource).unwrap_or(&Json::Null)
    }

    // -------------------------------------------------------------------------------- Values

    pub fn value(&self, json: &Json) -> Value {
        match json {
            Json::Null => Value::Nil,
            Json::Bool(value) => Value::Bool(*value),
            Json::Number(number) => match number.as_i64() {
                Some(number) => number.into(),
                None => number.as_f64().expect("a float").into(),
            },
            Json::String(text) => text.as_str().into(),
            Json::Array(items) => Value::list(items.iter().map(|item| self.value(item))),
            Json::Object(object) => {
                let (kind, json) = object.iter().next().expect("a tagged value");
                match kind.as_str() {
                    "a" => Value::Atom(atom(json)),
                    "l" => self.value(json),
                    "m" => Value::map(self.map(json)),
                    "at" => at(json).into(),
                    "period" => {
                        let at = |day: &Json| Value::from((!day.is_null()).then(|| at(day)));
                        ash::value::Range::new(at(&json[0]), at(&json[1])).into()
                    }
                    "signal" => list![map! {
                        signal_module: atom!("Diff.Signals"),
                        signal: atom(json),
                    }],
                    // An embedded record, made without an action.
                    "embed" => {
                        let mut record = Record::new(self.resource(text(&json[0])));
                        for (name, value) in self.map(&json[1]) {
                            record.put(name.as_atom().unwrap(), value);
                        }
                        record.into()
                    }
                    "rec" => {
                        let day = &json[3];
                        let found = self.find_at(text(&json[0]), json[1].as_i64().unwrap(), day);
                        let Some(mut record) = found else { return Value::Nil };
                        // Relationships that the actor has loaded.
                        for name in items(&json[2]) {
                            let key = record.value(format!("{}_id", text(name)).as_str());
                            let related =
                                key.as_int().and_then(|key| self.find_at("User", key as i64, day));
                            record.put(atom(name), related);
                        }
                        record.into()
                    }
                    kind => panic!("unknown value: {kind}"),
                }
            }
        }
    }
    pub fn map(&self, json: &Json) -> Map {
        let items = json.as_object().into_iter().flatten();
        items.map(|(name, value)| (Value::atom(name.as_str()), self.value(value))).collect()
    }
    fn tenant_of(&self, resource: &str, id: i64) -> Value {
        let seeds = items(&self.json["seeds"][resource]);
        let seed = seeds.iter().find(|seed| seed["id"] == id).unwrap_or(&Json::Null);
        let strategy = &self.definition(resource)["multitenancy"]["strategy"];
        self.value(&seed[if strategy == "attribute" { "org_id" } else { "tenant" }])
    }
    /// A record as it is stored, with every attribute.
    pub fn record(&self, resource: &str, id: i64) -> Record {
        self.record_at(resource, id, &Json::Null)
    }
    pub fn record_at(&self, resource: &str, id: i64, as_of: &Json) -> Record {
        self.find_at(resource, id, as_of).unwrap_or_else(|| panic!("no {resource} {id}"))
    }
    fn find_at(&self, resource: &str, id: i64, as_of: &Json) -> Option<Record> {
        let tenant = self.tenant_of(resource, id);
        let resource = self.resource(resource);
        let mut query = Query::new(resource).filter(expr!(id == ^id)).set_tenant(tenant.clone());
        if !as_of.is_null() && resource.is_temporal() {
            query = query.as_of(at(as_of));
        }
        query.select = Some(resource.attribute_names());
        query.private.internal = true;
        let opts = Opts { tenant: tenant.into_option(), ..opts! { authorize: false } };
        ash::read(query, opts).unwrap().into_records().pop()
    }

    // --------------------------------------------------------------------------- Expressions

    pub fn expr(&self, json: &Json) -> Expr {
        let Some(parts) = json.as_array() else { return Expr::value(self.value(json)) };
        let names = |json: &Json| -> Vec<Atom> { items(json).iter().map(atom).collect() };
        let path =
            |json: &Json| -> Vec<Value> { atoms(json).into_iter().map(Value::Atom).collect() };
        let arg = |index: usize| self.expr(&parts[index]);
        match text(&parts[0]) {
            "ref" if parts.len() == 2 => Expr::field(atom(&parts[1])),
            "ref" => Expr::reference(Ref::new(RefField::Name(atom(&parts[2])), names(&parts[1]))),
            "val" => Expr::value(self.value(&parts[1])),
            "actor" => Expr::Template(Template::Actor(path(&parts[1]))),
            "context" => Expr::Template(Template::Context(path(&parts[1]))),
            "arg" => Expr::arg(atom(&parts[1])),
            "aref" => Expr::atomic_ref(atom(&parts[1])),
            "tenant" => Expr::Template(Template::Tenant),
            "parent" => Expr::parent(arg(1)),
            "exists" => exists(vec![], names(&parts[1]), arg(2)),
            "exists_at" => exists(names(&parts[1]), names(&parts[2]), arg(3)),
            "exists_in" => Expr::Exists(Arc::new(Exists {
                path: vec![],
                expr: arg(2),
                at_path: vec![],
                resource: Some(self.reference(&parts[1])),
                input: false,
            })),
            "agg" => {
                let mut path = names(&parts[2]);
                let target = Ref::new(RefField::Name(path.pop().expect("a path")), path);
                let mut named = vec![];
                if let Some(field) = opt_atom(&parts[3]["field"]) {
                    named.push((atom!("field"), Expr::value(field)));
                }
                let filter = &parts[3]["filter"];
                if !filter.is_null() {
                    let query = kw! { filter: Value::expr(self.expr(filter)) };
                    named.push((atom!("query"), Expr::value(query)));
                }
                self.call(atom(&parts[1]), vec![Expr::reference(target)], named)
            }
            "calc" => {
                let args = parts[2].as_object().into_iter().flatten();
                let named = args.map(|(k, v)| (Atom::new(k), self.expr(v))).collect();
                self.call(atom(&parts[1]), vec![], named)
            }
            "if" => Expr::call("if", vec![arg(1), arg(2), arg(3)]),
            "not" => ash::__private::not(arg(1)),
            "and" => ash::__private::and(arg(1), arg(2)),
            "or" => ash::__private::or(arg(1), arg(2)),
            "call" => Expr::call(atom(&parts[1]), (2..parts.len()).map(arg).collect()),
            operator => Expr::op(operator, arg(1), arg(2)),
        }
    }
    fn call(&self, name: Atom, args: Vec<Expr>, named: Vec<(Atom, Expr)>) -> Expr {
        let named = (!named.is_empty()).then_some(named);
        let call = Call { name, args, relationship_path: vec![], operator: false, named };
        Expr::Call(Arc::new(call))
    }

    // -------------------------------------------------------------------------------- Checks

    fn check(&self, c: &Json) -> CheckRef {
        let key = || atom(&c["k"]);
        match text(&c["c"]) {
            "always" => always(),
            "never" => never(),
            "actor_present" => actor_present(),
            "actor_absent" => actor_absent(),
            "private_action?" => private_action(),
            "fails" => CheckRef::new(Fails),
            "action_type" => action_type(atoms(&c["v"])),
            "action" => action(atoms(&c["v"])),
            "resource" => {
                checks::resource(items(&c["v"]).iter().map(|r| self.reference(r)).collect())
            }
            "selecting" => selecting(key()),
            "loading" => loading(key()),
            "just_created_with_action" => just_created_with_action(key()),
            "changing_relationships" => changing_relationships(atoms(&c["v"])),
            "relating_to_actor" => relating_to_actor(key()),
            "actor_attribute_equals" => actor_attribute_equals(key(), self.value(&c["v"])),
            "context_equals" => context_equals(atoms(&c["k"]), self.value(&c["v"])),
            "accessing_from" => accessing_from(self.reference(&c["r"]), key()),
            "filtering_on" => filtering_on(Some(atoms(&c["p"])), key()),
            "signal_in" => signal_in(SignalsRef(signals), key()),
            "changing_attributes" => {
                let mut changing = Keyword::new();
                for change in items(&c["v"]) {
                    let mut options = Keyword::new();
                    for option in items(&change[1]) {
                        options.put(atom(&option[0]), self.value(&option[1]));
                    }
                    changing.put(atom(&change[0]), options);
                }
                changing_attributes(changing)
            }
            "relates_to_actor_via" => {
                relates_to_actor_via(atoms(&c["p"]), kw! { field: opt_atom(&c["field"]) })
            }
            "can_read" => can_read(atoms(&c["p"]), kw! { action: opt_atom(&c["action"]) }),
            "matches" => {
                let new = || {
                    let (key, value) = (key(), self.value(&c["v"]));
                    let matches =
                        move |actor: &Value, _: &PolicyState| actor.get_field(key) == Some(&value);
                    checks::matches(text(&c["d"]), matches)
                };
                self.functions.borrow_mut().entry(c.to_string()).or_insert_with(new).clone()
            }
            "expr" => expression(self.expr(&c["e"])),
            "role" => simple_check(HasRole { role: self.value(&c["v"]) }),
            "where" => filter_check(Where {
                description: text(&c["d"]).to_owned(),
                expr: self.expr(&c["e"]),
                reject: (!c["reject"].is_null()).then(|| self.expr(&c["reject"])),
            }),
            kind @ ("sees" | "sees_later") => CheckRef::new(Sees {
                field: key(),
                min: c["min"].as_i64().unwrap(),
                strict: c["strict"].as_bool().map_or(CheckOutcome::Unknown, Into::into),
                later: kind == "sees_later",
            }),
            kind => panic!("unknown check: {kind}"),
        }
    }
    fn conditions(&self, policy: &Json) -> Vec<CheckRef> {
        items(&policy["cond"]).iter().map(|c| self.check(c)).collect()
    }
    fn rules(&self, policy: &Json) -> Vec<PolicyCheck> {
        let rule = |rule: &Json| {
            let effect = match text(&rule[0]) {
                "authorize_if" => Effect::AuthorizeIf,
                "authorize_unless" => Effect::AuthorizeUnless,
                "forbid_if" => Effect::ForbidIf,
                _ => Effect::ForbidUnless,
            };
            let name = rule[2].as_str().map(str::to_owned);
            PolicyCheck { name, ..PolicyCheck::new(effect, self.check(&rule[1])) }
        };
        items(&policy["checks"]).iter().map(rule).collect()
    }
    fn policy(&self, p: &Json) -> PolicyEntry {
        if p["t"] == "group" {
            let entries = items(&p["policies"]).iter().map(|p| self.policy(p)).collect();
            return PolicyGroup { condition: self.conditions(p), entries }.into();
        }
        let message = &p["msg"];
        let error_message = if let Some(text) = message["message"].as_str() {
            let text = text.to_owned();
            Some(ErrorMessage::function(move |subject, context: &ErrorMessageContext| {
                let kind = match subject {
                    ash::Subject::Query(_) => "Ash.Query",
                    ash::Subject::Changeset(_) => "Ash.Changeset",
                    ash::Subject::ActionInput(_) => "Ash.ActionInput",
                };
                let action = context.action.as_ref().unwrap().name;
                format!(
                    "{text} {kind} {:?} {action} {} {:?}",
                    context.resource,
                    context.actor.is_none(),
                    context.domain.unwrap(),
                )
            }))
        } else if let Some(text) = message["error"].as_str() {
            let text = text.to_owned();
            Some(ErrorMessage::function(move |_, _| {
                AshError::invalid_attribute("custom", text.clone())
            }))
        } else {
            message.as_str().map(Into::into)
        };
        Policy {
            condition: self.conditions(p),
            checks: self.rules(p),
            bypass: p["t"] == "bypass",
            description: p["desc"].as_str().map(str::to_owned),
            access_type: access_type(&p["access"]),
            error_message,
            location: None,
        }
        .into()
    }
    fn field_policy(&self, p: &Json) -> FieldPolicy {
        let fields = match &p["fields"] {
            Json::String(_) => FieldSelection::All,
            fields => FieldSelection::Fields(atoms(fields)),
        };
        FieldPolicy {
            fields,
            condition: self.conditions(p),
            checks: self.rules(p),
            bypass: p["bypass"] == true,
            description: p["desc"].as_str().map(str::to_owned),
        }
    }
    fn policies(&self, json: &Json) -> PoliciesDsl {
        PoliciesDsl {
            default_access_type: access_type(&json["default_access"]).unwrap_or_default(),
            entries: items(&json["policies"]).iter().map(|p| self.policy(p)).collect(),
            field_policies: items(&json["field_policies"])
                .iter()
                .map(|p| self.field_policy(p))
                .collect(),
            private_fields: json["private_fields"].as_str().map(|name| match name {
                "show" => PrivateFields::Show,
                "hide" => PrivateFields::Hide,
                _ => PrivateFields::Include,
            }),
        }
    }

    // ----------------------------------------------------------------------------- Resources

    fn type_of(&self, json: &Json) -> TypeRef {
        match json {
            Json::Array(parts) if parts[0] == "embedded" => {
                TypeRef::from(self.resource(text(&parts[1])))
            }
            Json::Array(parts) => TypeRef::array(self.type_of(&parts[1])),
            name => TypeRef::from(text(name)),
        }
    }
    fn attribute(&self, a: &Json) -> Attribute {
        Attribute {
            primary_key: a["pk"] == true,
            allow_nil: a["allow_nil"] != false,
            public: a["public"] != false,
            always_select: a["always_select"] == true,
            select_by_default: a["select_by_default"] != false,
            sensitive: a["sensitive"] == true,
            default: (!a["default"].is_null()).then(|| self.value(&a["default"]).into()),
            ..Attribute::new(atom(&a["name"]), self.type_of(&a["type"]))
        }
    }
    fn argument(&self, a: &Json) -> Argument {
        Argument {
            allow_nil: a["allow_nil"] != false,
            default: (!a["default"].is_null()).then(|| self.value(&a["default"]).into()),
            ..Argument::new(atom(&a["name"]), self.type_of(&a["type"]))
        }
    }
    fn arguments(&self, json: &Json) -> Vec<Argument> {
        items(json).iter().map(|a| self.argument(a)).collect()
    }
    fn relationship(&self, r: &Json) -> Relationship {
        let type_ = match text(&r["type"]) {
            "belongs_to" => RelationshipType::BelongsTo,
            "has_one" => RelationshipType::HasOne,
            "has_many" => RelationshipType::HasMany,
            _ => RelationshipType::ManyToMany,
        };
        let new = Relationship::new(type_, atom(&r["name"]), Some(self.reference(&r["to"])));
        Relationship {
            source_attribute: opt_atom(&r["source"]),
            destination_attribute: opt_atom(&r["destination"]),
            public: r["public"] != false,
            read_action: opt_atom(&r["read_action"]),
            authorize_read_with: authorize_with(&r["authorize_read_with"])
                .unwrap_or(AuthorizeWith::Filter),
            allow_forbidden_field: r["allow_forbidden_field"] == true,
            define_attribute: false,
            through: (!r["through"].is_null()).then(|| self.reference(&r["through"])),
            source_attribute_on_join_resource: opt_atom(&r["join_source"]),
            destination_attribute_on_join_resource: opt_atom(&r["join_destination"]),
            filter: (!r["filter"].is_null()).then(|| self.expr(&r["filter"])),
            ..new
        }
    }
    fn calculation(&self, c: &Json) -> CalculationDef {
        let (name, type_) = (atom(&c["name"]), self.type_of(&c["type"]));
        let calculation = match c["upper"].as_str() {
            Some(field) => {
                let field = Atom::new(field);
                let upper = calculation_fn(move |records, _| {
                    let upper = |record: &Record| match record.value(field) {
                        Value::Str(text) => text.to_uppercase().into(),
                        Value::ForbiddenField(_) => "Ash.ForbiddenField".into(),
                        Value::NotLoaded(_) => "Ash.NotLoaded".into(),
                        other => other,
                    };
                    Ok(records.iter().map(upper).collect::<Vec<Value>>())
                });
                CalculationDef { load: field.into(), ..CalculationDef::new(name, type_, upper) }
            }
            None => CalculationDef::new(name, type_, self.expr(&c["expr"])),
        };
        CalculationDef {
            public: c["public"] != false,
            authorize: c["authorize"] == true,
            arguments: self.arguments(&c["args"]),
            ..calculation
        }
    }
    fn aggregate(&self, a: &Json) -> AggregateDef {
        let target = AggregateTarget::Relationship(atoms(&a["path"]));
        AggregateDef {
            field: opt_atom(&a["field"]),
            public: a["public"] != false,
            authorize: a["authorize"] != false,
            read_action: opt_atom(&a["read_action"]),
            filter: (!a["filter"].is_null()).then(|| self.expr(&a["filter"])),
            sort: (!a["sort"].is_null()).then(|| sort(&a["sort"])),
            ..AggregateDef::new(atom(&a["name"]), aggregate_kind(&a["kind"]), target)
        }
    }
    fn action(&self, a: &Json) -> Action {
        let accept = &a["accept"];
        let type_ = match text(&a["type"]) {
            "create" => ActionType::Create,
            "read" => ActionType::Read,
            "update" => ActionType::Update,
            "destroy" => ActionType::Destroy,
            _ => ActionType::Action,
        };
        let new = Action::new(type_, atom(&a["name"]));
        let is = |name: &str| a[name] == true;
        let mut steps: Vec<ActionStep> = items(&a["changes"])
            .iter()
            .map(|change| ActionStep::Change(ChangeDef::new(self.change(change))))
            .collect();
        if !a["prepare"].is_null() {
            let prepare = &a["prepare"];
            let mut options = Keyword::new();
            if !prepare["filter"].is_null() {
                options.put("filter", Value::expr(self.expr(&prepare["filter"])));
            }
            if let Some(limit) = prepare["limit"].as_i64() {
                options.put("limit", limit);
            }
            steps.push(ActionStep::Preparation(PreparationDef::new(build(options))));
        }
        let pagination = a["pagination"].as_object().map(|_| {
            let is = |name: &str| a["pagination"][name] == true;
            Pagination {
                offset: is("offset?"),
                keyset: is("keyset?"),
                required: a["pagination"]["required?"] != false,
                ..Pagination::default()
            }
        });
        let (mut returns, mut constraints) = (TypeRef::from("string"), Keyword::new());
        let run = if let Some(as_) = a["run"]["records"].as_str() {
            let load: Vec<Atom> = atoms(&a["run"]["load"]);
            let one = kw! { instance_of: Atom::new(&self.module(text(&a["of"]))) };
            let many = kw! { items: one.clone() };
            let list = TypeRef::array(TypeRef::from("struct"));
            (returns, constraints) = match as_ {
                "one" => (TypeRef::from("struct"), one),
                "many" => (list, many),
                _ => {
                    let first = kw! { type: atom!("struct"), constraints: one };
                    let all = kw! { type: list, constraints: many };
                    (TypeRef::from("map"), kw! { fields: kw! { first: first, all: all } })
                }
            };
            let as_ = as_.to_owned();
            Some(ash::resource::action_impl::action_fn(move |input: &ash::ActionInput, _| {
                let load = LoadStatement(load.iter().map(|name| (*name).into()).collect());
                let mut query =
                    Query::new(input.resource).set_tenant(input.tenant.clone()).load(load);
                query.private.internal = true;
                let found = ash::read(query.sort(["id"]), opts! { authorize: false })?;
                let records = found.into_records();
                let first = records.first().cloned();
                Ok(match as_.as_str() {
                    "one" => first.into(),
                    "many" => Value::list(records),
                    _ => map! { first: first, all: Value::list(records) }.into(),
                })
            }))
        } else {
            a["run"].as_str().map(|argument| {
                let argument = Atom::new(argument);
                ash::resource::action_impl::action_fn(move |input: &ash::ActionInput, _| {
                    Ok(Value::from(format!("ran {}", input.get_argument(argument))))
                })
            })
        };
        let manual = is("manual").then(|| match type_ {
            ActionType::Create => Manual::Create(manual_create_fn(|changeset, _| {
                data_layer::create(changeset.resource, changeset).map_err(|error| error.error)
            })),
            ActionType::Update => Manual::Update(manual_update_fn(|changeset, _| {
                data_layer::update(changeset.resource, changeset).map_err(|error| error.error)
            })),
            ActionType::Destroy => Manual::Destroy(manual_destroy_fn(|changeset, _| {
                data_layer::destroy(changeset.resource, changeset).map_err(|error| error.error)?;
                Ok(changeset.data_record().cloned().expect("the record to destroy"))
            })),
            _ => Manual::Read(Arc::new(ReadEverything)),
        });
        Action {
            public: a["public?"] != false,
            primary: is("primary?"),
            transaction: a["transaction?"].as_bool(),
            require_atomic: a["require_atomic?"].as_bool().unwrap_or(new.require_atomic),
            allow_post_action_authorization: is("allow_post_action_authorization?"),
            accept: (!accept.is_null()).then(|| Accept::Names(atoms(accept))),
            arguments: self.arguments(&a["args"]),
            filter: (!a["filter"].is_null()).then(|| self.expr(&a["filter"])),
            returns: run.as_ref().map(|_| returns),
            constraints,
            manual,
            run,
            steps,
            pagination,
            multitenancy: match a["multitenancy"].as_str() {
                Some("bypass") => MultitenancyMode::Bypass,
                Some("allow_global") => MultitenancyMode::AllowGlobal,
                _ => MultitenancyMode::Enforce,
            },
            ..new
        }
    }
    fn change(&self, json: &Json) -> Arc<dyn change::Change> {
        let name = || atom(&json[1]);
        match text(&json[0]) {
            "set_attribute" => changes::set_attribute(name(), self.value(&json[2]), kw! {}),
            "set_from_arg" => changes::set_attribute(name(), Expr::arg(atom(&json[2])), kw! {}),
            "atomic_update" => changes::atomic_update(name(), self.expr(&json[2]), kw! {}),
            "relate_actor" => {
                let mut options = Keyword::new();
                for (name, value) in json[2].as_object().into_iter().flatten() {
                    options.put(name.as_str(), self.value(value));
                }
                changes::relate_actor(name(), options)
            }
            "manage" => {
                let mut options = kw! { type: atom(&json[3]) };
                for (name, value) in json[4].as_object().into_iter().flatten() {
                    options.put(name.as_str(), self.value(value));
                }
                changes::manage_relationship(name(), Some(atom(&json[2])), options)
            }
            "filter" => changes::filter(self.expr(&json[1])),
            "before_transaction" => changes::before_transaction(|c, _| Ok(c), kw! {}),
            "load" => changes::load(atoms(&json[1])),
            kind => panic!("unknown change: {kind}"),
        }
    }

    fn interface(&self, i: &Json) -> Interface {
        Interface {
            action: opt_atom(&i["action"]).unwrap_or_else(|| atom(&i["name"])),
            get: i["get?"] == true,
            get_by: atoms(&i["get_by"]),
            args: atoms(&i["args"]).into_iter().map(InterfaceArg::Required).collect(),
            ..Interface::new(atom(&i["name"]))
        }
    }

    pub fn build(&self) -> Result<()> {
        let domain = Atom::new(&self.module("Domain"));
        let embedded = items(&self.json["embedded"]).iter();
        for r in embedded.chain(items(&self.json["resources"])) {
            let mut dsl = ResourceDsl::new(self.module(text(&r["name"])).as_str());
            dsl.embedded = r["embedded"] == true;
            if !dsl.embedded {
                dsl.domain = Some(ash::DomainRef::Named(domain));
            }
            if r["authorizers"].is_array() {
                dsl.authorizers = super::authorizers::authorizers(r, self);
            } else if r["authorizer"] != false {
                dsl.authorizers = vec![&PolicyAuthorizer];
            }
            dsl.validate_domain_inclusion = false;
            let mut section = DslSection::default();
            if r["layer"] == "mnesia" {
                dsl.data_layer = Some(&Mnesia);
                let table = format!("{}{}", self.name, text(&r["name"]));
                section.options.put("table", Atom::new(&table));
                dsl.sections.insert(atom!("mnesia"), section);
            } else if !dsl.embedded {
                dsl.data_layer = Some(&Ets);
                section.options.put("private?", true);
                if r["transactions"] == true {
                    section.options.put("transaction_group", Atom::new(self.name));
                }
                dsl.sections.insert(atom!("ets"), section);
            }
            dsl.temporal = opt_atom(&r["temporal"])
                .map(|attribute| Temporal { attribute, ..Temporal::default() });
            for identity in items(&r["identities"]) {
                let keys = atoms(&identity[1]);
                let keys: Vec<&str> = keys.iter().map(Atom::as_str).collect();
                dsl.identities.push(Identity::new(atom(&identity[0]), &keys));
            }
            dsl.interfaces = items(&r["interfaces"]).iter().map(|i| self.interface(i)).collect();
            dsl.base_filter = (!r["base_filter"].is_null()).then(|| self.expr(&r["base_filter"]));
            let tenancy = &r["multitenancy"];
            dsl.multitenancy = tenancy["strategy"].as_str().map(|strategy| Multitenancy {
                strategy: match strategy {
                    "context" => MultitenancyStrategy::Context,
                    _ => MultitenancyStrategy::Attribute,
                },
                attribute: opt_atom(&tenancy["attribute"]),
                global: tenancy["global"] == true,
                ..Multitenancy::default()
            });
            dsl.attributes = items(&r["attributes"]).iter().map(|a| self.attribute(a)).collect();
            dsl.relationships =
                items(&r["relationships"]).iter().map(|r| self.relationship(r)).collect();
            dsl.calculations =
                items(&r["calculations"]).iter().map(|c| self.calculation(c)).collect();
            dsl.aggregates = items(&r["aggregates"]).iter().map(|a| self.aggregate(a)).collect();
            for a in items(&r["actions"]) {
                if a["type"] == "defaults" {
                    for default in items(&a["v"]) {
                        let (name, accept) = match default {
                            Json::Array(parts) => {
                                (&parts[0], Some(Accept::Names(atoms(&parts[1]))))
                            }
                            name => (name, None),
                        };
                        let type_ = match text(name) {
                            "create" => ActionType::Create,
                            "read" => ActionType::Read,
                            "update" => ActionType::Update,
                            _ => ActionType::Destroy,
                        };
                        dsl.default_actions.push(DefaultAction { type_, accept });
                    }
                } else {
                    dsl.actions.push(self.action(a));
                }
            }
            dsl.policies = self.policies(r);
            dsl.build()?;
        }
        let json = &self.json["domain"];
        let mut dsl = ash::domain::DomainDsl::new(domain);
        for r in items(&self.json["resources"]) {
            dsl = dsl.add(self.reference(&r["name"]));
        }
        dsl.validate_config_inclusion = false;
        dsl.require_actor = json["require_actor"] == true;
        dsl.authorize = match json["authorize"].as_str() {
            Some("always") => ash::domain::AuthorizeWhen::Always,
            Some("when_requested") => ash::domain::AuthorizeWhen::WhenRequested,
            _ => ash::domain::AuthorizeWhen::ByDefault,
        };
        dsl.policies = self.policies(json);
        dsl.build()?;
        Ok(())
    }
    fn has_mnesia(&self) -> bool {
        items(&self.json["resources"]).iter().any(|r| r["layer"] == "mnesia")
    }

    // ---------------------------------------------------------------------------------- Data

    pub fn reset(&self) {
        Ets::stop_private();
        if self.has_mnesia() {
            for r in items(&self.json["resources"]) {
                Mnesia::delete_table(self.resource(text(&r["name"]))).unwrap();
            }
            Mnesia::start(Some(self.domain()), &[]).unwrap();
        }
        for r in items(&self.json["resources"]) {
            let name = text(&r["name"]);
            for seed in items(&self.json["seeds"][name]) {
                let mut values = self.map(seed);
                let tenant = values.remove(&Value::atom("tenant")).and_then(Value::into_option);
                let opts = Opts { tenant, ..Opts::default() };
                ash::seed::seed(self.resource(name), values, opts).unwrap();
            }
        }
    }
    /// Everything that is stored, without the filters of the resource.
    pub fn dump(&self) -> Json {
        let mut dump = serde_json::Map::new();
        for r in items(&self.json["resources"]) {
            let name = text(&r["name"]);
            let resource = self.resource(name);
            let tenants = match r["multitenancy"]["strategy"].as_str() {
                Some("context") => items(&self.json["tenants"]).to_vec(),
                _ => vec![Json::Null],
            };
            let mut rows = vec![];
            for tenant in tenants {
                let mut query = data_layer::resource_to_query(resource, Some(self.domain()));
                if !tenant.is_null() {
                    query = data_layer::set_tenant(resource, query, &self.value(&tenant)).unwrap();
                }
                for record in data_layer::run_query(query, resource).unwrap() {
                    let mut row = super::results::record(&record);
                    if !tenant.is_null() {
                        row["tenant"] = tenant.clone();
                    }
                    rows.push(row);
                }
            }
            rows.sort_by_key(|row| {
                let first_day = row["v"]["valid_at"]["period"][0]["at"].to_string();
                let keys = ["id", "post_id", "tag_id"].map(|key| row["v"][key].to_string());
                (row["tenant"].to_string(), keys, first_day)
            });
            dump.insert(name.to_owned(), rows.into());
        }
        dump.into()
    }

    pub fn aggregate_opts(&self, json: &Json) -> AggregateOpts {
        let mut opts = AggregateOpts::new();
        opts.field = opt_atom(&json["field"]).map(RefField::Name);
        opts.filter = (!json["filter"].is_null()).then(|| self.expr(&json["filter"]));
        opts
    }
}
pub fn aggregate_kind(json: &Json) -> AggregateKind {
    match text(json) {
        "count" => AggregateKind::Count,
        "first" => AggregateKind::First,
        "sum" => AggregateKind::Sum,
        "list" => AggregateKind::List,
        "max" => AggregateKind::Max,
        "min" => AggregateKind::Min,
        "avg" => AggregateKind::Avg,
        _ => AggregateKind::Exists,
    }
}
fn access_type(json: &Json) -> Option<AccessType> {
    Some(match json.as_str()? {
        "strict" => AccessType::Strict,
        "runtime" => AccessType::Runtime,
        _ => AccessType::Filter,
    })
}
pub fn authorize_with(json: &Json) -> Option<AuthorizeWith> {
    Some(match json.as_str()? {
        "error" => AuthorizeWith::Error,
        _ => AuthorizeWith::Filter,
    })
}

/// Like the original, `exists(a, exists(b, ..))` is `exists(a.b, ..)`.
fn exists(at_path: Vec<Atom>, mut path: Vec<Atom>, expr: Expr) -> Expr {
    Expr::Exists(Arc::new(match expr {
        Expr::Exists(inner) if inner.related() && inner.at_path.is_empty() => {
            path.extend_from_slice(&inner.path);
            Exists { at_path, path, ..Arc::unwrap_or_clone(inner) }
        }
        expr => Exists { at_path, path, expr, resource: None, input: false },
    }))
}
