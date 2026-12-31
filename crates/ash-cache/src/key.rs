//! What the result of a read depends on.
//!
//! Everything is written out and hashed. Whatever is not known here to be the same every time, such as a function
//! or the current time, is an error, and the read is not cached. So something new in Ash can make a read slower,
//! but never wrong.

use crate::bytes::{Reason, Writer};
use ash::data_layer::cache::FinalRead;
use ash::data_layer::ets::Ets;
use ash::data_layer::{Feature, can, query_context};
use ash::expr::{BoolOp, FunctionExpr, Ref, RefField, Template, function};
use ash::filter::{HydrateContext, hydrate_refs};
use ash::process::with_stack;
use ash::query::{Aggregate, QueryCalculation};
use ash::resource::{ActionStep, ActionType, AggregateKind, PreparationDef, Relationship};
use ash::sort::SortItem;
use ash::{Atom, Expr, Filter, Map, Query, Resource, TypeRef, Value};
use parking_lot::RwLock;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

type Hash = [u8; 32];
type Written = Result<(), Reason>;

/// Tells the keys of different versions apart.
const VERSION: u8 = 1;
/// The built in functions with a result that does not only depend on their arguments.
const UNSTABLE: [&str; 6] = ["now", "today", "ago", "from_now", "lazy", "fragment"];
/// The calculation that `calculate :total, :decimal, expr(..)` makes.
const EXPRESSION: &str = "Ash.Resource.Calculation.Expression";
const MAX_DEPTH: usize = 2_000;

/// What identifies the result of a read, as long as no record has changed.
pub(crate) struct Key {
    hash: Hash,
    /// All resources whose records matter.
    pub uses: Vec<Resource>,
}
impl Key {
    pub fn of(read: FinalRead<'_>) -> Result<Key, Reason> {
        let resource = read.query.resource;
        let mut description = Description {
            out: Writer::for_key(),
            uses: BTreeSet::from([resource]),
            scopes: vec![resource],
            depends_on_reader: false,
            described: HashSet::new(),
            depth: 0,
        };
        description.read(read)?;
        let Description { out, uses, .. } = description;
        let mut hash = Sha256::new();
        hash.update(out.bytes);
        uses.iter().for_each(|resource| hash.update(definition(*resource)));
        Ok(Key { hash: hash.finalize().into(), uses: uses.into_iter().collect() })
    }
    pub fn with_generations(&self, generations: &[Vec<u8>]) -> String {
        let mut hash = Sha256::new();
        hash.update(self.hash);
        for generation in generations {
            hash.update((generation.len() as u64).to_le_bytes());
            hash.update(generation);
        }
        hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

struct Description {
    out: Writer,
    uses: BTreeSet<Resource>,
    /// What names are looked up in, the innermost last. `parent(..)` goes one back.
    scopes: Vec<Resource>,
    /// Data layers read related records for the actor and tenant of the read.
    depends_on_reader: bool,
    /// The relationships and actions that were looked at, by their resource.
    described: HashSet<(Resource, &'static str, Atom)>,
    depth: usize,
}

impl Description {
    fn read(&mut self, FinalRead { query, calculations }: FinalRead<'_>) -> Written {
        self.out.byte(VERSION);
        self.out.atom(query.resource.name());
        let action = query.action.as_ref().ok_or("it has no action")?;
        if action.modify_query.is_some() {
            return Err("it has `modify_query`, which can do anything".into());
        }
        self.out.atom(action.name);
        self.records(query)?;
        self.out.all(query.select.iter().flatten().collect::<Vec<_>>(), |out, name| {
            out.atom(*name);
            Ok(())
        })?;
        self.out.number(query.aggregates.len() as u64);
        for (name, aggregate) in &query.aggregates {
            self.literal(name)?;
            self.aggregate(aggregate)?;
        }
        self.out.number(calculations.len() as u64);
        for (calculation, expr) in calculations {
            self.calculation(calculation, Some(expr))?;
        }
        self.context(query)
    }
    /// Which records there are, in which order.
    fn records(&mut self, query: &Query) -> Written {
        if !query.combination_of.is_empty() {
            return Err("it combines several queries".into());
        }
        if query.lock.is_some() {
            return Err("it locks the records".into());
        }
        self.filter(query.filter.as_ref())?;
        self.sort(&query.sort)?;
        self.sort(query.distinct.as_deref().unwrap_or_default())?;
        self.out.byte(query.distinct.is_some().into());
        self.sort(&query.distinct_sort)?;
        for number in [query.limit, Some(query.offset)] {
            self.out.option(number, |out, number| {
                out.number(number as u64);
                Ok(())
            })?;
        }
        for tenant in [&query.tenant, &query.to_tenant] {
            self.out.option(tenant.as_ref(), Writer::value)?;
        }
        self.out.option(query.as_of.clone().map(Value::from).as_ref(), Writer::value)
    }
    /// What else the data layer gets to know.
    fn context(&mut self, query: &Query) -> Written {
        let mut context = without_shared(&query_context(query));
        let private = context.remove_name("private");
        let mut private = private.as_ref().and_then(Value::as_map).cloned().unwrap_or_default();
        let who = ["actor", "tenant", "authorize?", "as_of"].map(|name| private.remove_name(name));
        self.out.map(&context)?;
        self.out.map(&private)?;
        if self.depends_on_reader {
            for value in &who {
                self.out.option(value.as_ref(), Writer::value)?;
            }
            self.out.option(query.domain, |out, domain| {
                out.atom(domain.name());
                Ok(())
            })?;
        }
        for resource in &self.uses {
            if resource.is_temporal() && query.as_of.is_none() {
                return Err(format!("{resource:?} is read as of now").into());
            }
            if Ets::is_private(*resource) {
                return Err(
                    format!("the table of {resource:?} is only there for one thread").into()
                );
            }
        }
        Ok(())
    }

    fn filter(&mut self, filter: Option<&Filter>) -> Written {
        match filter.and_then(|filter| filter.expression.as_ref()) {
            Some(expr) => {
                self.out.byte(1);
                self.expr(expr)
            }
            None => {
                self.out.byte(0);
                Ok(())
            }
        }
    }
    fn sort(&mut self, sort: &[SortItem]) -> Written {
        self.out.number(sort.len() as u64);
        sort.iter().try_for_each(|item| {
            self.out.text(&format!("{:?}", item.order));
            self.field(&item.field)
        })
    }
    fn aggregate(&mut self, aggregate: &Aggregate) -> Written {
        if aggregate.implementation.is_some() || matches!(aggregate.kind, AggregateKind::Custom(_))
        {
            return Err("it has an aggregate of its own kind".into());
        }
        self.out.text(aggregate.kind.as_str());
        self.path_names(&aggregate.relationship_path);
        self.out.text(&format!(
            "{} {} {} {} {:?} {:?}",
            aggregate.authorize,
            aggregate.include_nil,
            aggregate.uniq,
            aggregate.related,
            aggregate.multitenancy,
            aggregate.load,
        ));
        self.type_(aggregate.type_.as_ref())?;
        self.out.map(&aggregate.constraints.iter().cloned().collect())?;
        self.literal(&aggregate.default_value)?;
        self.out.map(&aggregate.read_action_arguments)?;
        self.out.map(&without_shared(&aggregate.context))?;

        self.depends_on_reader = true;
        let query = aggregate.query.as_deref();
        let destination = match aggregate.related {
            true => self.walk(aggregate.resource, &aggregate.relationship_path)?,
            false => query.ok_or("it has an aggregate without a query")?.resource,
        };
        self.uses.insert(destination);
        self.within(destination, |this| {
            this.action(destination, aggregate.read_action)?;
            if let Some(field) = &aggregate.field {
                this.field(field)?;
            }
            query.map_or(Ok(()), |query| this.nested(query))
        })?;
        self.out.number(aggregate.join_filters.len() as u64);
        for (path, filter) in &aggregate.join_filters {
            self.path_names(path);
            let resource = self.walk(aggregate.resource, path)?;
            self.within(resource, |this| this.expr(filter))?;
        }
        Ok(())
    }
    /// The query of an aggregate.
    fn nested(&mut self, query: &Query) -> Written {
        let has_hooks = !(query.before_action.is_empty()
            && query.after_action.is_empty()
            && query.before_transaction.is_empty()
            && query.after_transaction.is_empty()
            && query.around_transaction.is_empty()
            && query.authorize_results.is_empty());
        if has_hooks {
            return Err("it has an aggregate with hooks".into());
        }
        if let Some(action) = &query.action {
            self.action(query.resource, Some(action.name))?;
        }
        self.uses.insert(query.resource);
        self.out.map(&without_shared(&query_context(query)))?;
        self.records(query)
    }
    fn calculation(&mut self, calculation: &QueryCalculation, expr: Option<&Expr>) -> Written {
        self.literal(&calculation.name)?;
        self.out.text(&format!("{:?}", calculation.load));
        self.type_(calculation.type_.as_ref())?;
        self.out.map(&calculation.constraints.iter().cloned().collect())?;
        self.out.map(&calculation.context.arguments)?;
        match expr {
            Some(expr) => self.expr(expr),
            // Others can also have a function, which may be used in place of their expression.
            None if calculation.module.name().as_str() == EXPRESSION => {
                self.expr(&calculation.module.expression(&calculation.context))
            }
            None => Err(format!("the calculation {:?} can be a function", calculation.name).into()),
        }
    }
    fn type_(&mut self, type_: Option<&TypeRef>) -> Written {
        self.out.option(type_, |out, type_| {
            out.atom(type_.name());
            Ok(())
        })
    }

    fn expr(&mut self, expr: &Expr) -> Written {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("an expression in it is too deep".into());
        }
        let result = with_stack(|| self.parts(expr));
        self.depth -= 1;
        result
    }
    fn exprs<'a>(&mut self, exprs: impl IntoIterator<Item = &'a Expr>) -> Written {
        let exprs: Vec<&Expr> = exprs.into_iter().collect();
        self.out.number(exprs.len() as u64);
        exprs.into_iter().try_for_each(|expr| self.expr(expr))
    }
    fn parts(&mut self, expr: &Expr) -> Written {
        match expr {
            Expr::Value(value) => {
                self.out.byte(1);
                self.literal(value)
            }
            Expr::Ref(reference) => match reference.field {
                RefField::Name(_) => self.resolved(expr),
                _ => {
                    self.out.byte(2);
                    self.reference(reference)
                }
            },
            Expr::Call(_) => self.resolved(expr),
            // There can be a long row of them.
            Expr::Bool(op, ..) => {
                self.out.byte(if *op == BoolOp::And { 3 } else { 4 });
                self.exprs(expr.operands(*op))
            }
            Expr::Not(inner) => {
                self.out.byte(5);
                self.expr(inner)
            }
            Expr::Op(op) => {
                self.out.byte(6);
                self.out.text(&format!("{:?}", op.op));
                self.exprs([&op.left, &op.right])
            }
            Expr::Function(call) => {
                self.out.byte(7);
                self.function(call)
            }
            Expr::Exists(exists) => {
                self.out.byte(8);
                self.depends_on_reader = true;
                self.path_names(&exists.at_path);
                self.path_names(&exists.path);
                let destination = match &exists.resource {
                    Some(resource) => {
                        let resource = resource.get();
                        self.action(resource, None)?;
                        self.out.atom(resource.name());
                        self.uses.insert(resource);
                        resource
                    }
                    None => {
                        let at = self.walk(self.scope(), &exists.at_path)?;
                        self.walk(at, &exists.path)?
                    }
                };
                self.within(destination, |this| this.expr(&exists.expr))
            }
            Expr::Parent(inner) => {
                self.out.byte(9);
                if self.scopes.len() < 2 {
                    return Err("it refers to records of another query".into());
                }
                let scope = self.scopes.pop();
                let result = self.expr(inner);
                self.scopes.extend(scope);
                result
            }
            Expr::Custom(custom) => {
                self.out.byte(10);
                self.out.atom(custom.module.name());
                // One of these is used, and it is made of what is known here.
                self.exprs([&custom.expression].into_iter().chain(&custom.simple_expression))
            }
            Expr::List(items) => {
                self.out.byte(11);
                self.exprs(items)
            }
            Expr::Tuple(items) => {
                self.out.byte(12);
                self.exprs(items)
            }
            Expr::Map(items) => {
                self.out.byte(13);
                self.exprs(items.iter().flat_map(|(key, value)| [key, value]))
            }
            Expr::Template(template) => self.template(template),
            Expr::UpsertConflict(_) => Err("it refers to an upsert".into()),
        }
    }
    /// Expressions of definitions still have names in them.
    fn resolved(&mut self, expr: &Expr) -> Written {
        let resolved = self.resolve(expr)?;
        match &resolved {
            Expr::Call(call) => Err(format!("`{}` is not known", call.name).into()),
            Expr::Ref(reference) if matches!(reference.field, RefField::Name(_)) => {
                Err("it refers to a field that is not known".into())
            }
            resolved => self.expr(resolved),
        }
    }
    fn resolve(&self, expr: &Expr) -> Result<Expr, Reason> {
        let (scope, parents) = self.scopes.split_last().ok_or("it has no resource")?;
        let context = HydrateContext {
            parent_stack: parents.iter().rev().copied().collect(),
            ..HydrateContext::new(*scope)
        };
        // The message could have values in it.
        hydrate_refs(expr, &context).map_err(|_| "an expression in it is not valid".into())
    }
    fn function(&mut self, call: &FunctionExpr) -> Written {
        let name = call.func.name();
        let is_known = function::builtin(&name).is_some_and(|f| f.module() == call.func.module());
        if !is_known || UNSTABLE.contains(&name.as_str()) {
            return Err(format!("it uses `{name}(..)`, whose result can change").into());
        }
        self.out.atom(name);
        self.out.map(&call.extra)?;
        self.exprs(&call.args)
    }
    fn template(&mut self, template: &Template) -> Written {
        self.out.byte(14);
        match template {
            Template::Actor(path) => {
                self.depends_on_reader = true;
                self.out.byte(1);
                self.out.all(path, Writer::value)
            }
            Template::Tenant => {
                self.depends_on_reader = true;
                self.out.byte(2);
                Ok(())
            }
            // The arguments are written as well.
            Template::Arg(name) => {
                self.out.byte(3);
                self.out.atom(*name);
                Ok(())
            }
            _ => Err("it depends on the context".into()),
        }
    }
    fn literal(&mut self, value: &Value) -> Written {
        if let Value::Expr(expr) = value {
            self.out.byte(105);
            return self.expr(expr);
        }
        match value.as_resource() {
            Some(resource) => {
                self.uses.insert(resource);
                self.out.value(&Value::Resource(resource))
            }
            None => self.out.value(value),
        }
    }

    fn reference(&mut self, reference: &Ref) -> Written {
        if reference.combinations {
            return Err("it combines several queries".into());
        }
        self.path_names(&reference.relationship_path);
        let resource = self.walk(self.scope(), &reference.relationship_path)?;
        let scope = self.scopes.pop();
        self.scopes.push(resource);
        let result = self.field(&reference.field);
        self.scopes.pop();
        self.scopes.extend(scope);
        result
    }
    fn field(&mut self, field: &RefField) -> Written {
        match field {
            RefField::Name(name) => {
                let scope = self.scope();
                let attribute = scope.attribute(*name).ok_or("it has a field without a type")?;
                self.field(&RefField::Attribute(attribute.clone()))
            }
            RefField::Attribute(attribute) => {
                self.out.byte(1);
                self.out.atom(attribute.name);
                self.out.atom(attribute.type_.name());
                Ok(())
            }
            RefField::Calculation(calculation) => {
                self.out.byte(2);
                self.calculation(calculation, None)
            }
            RefField::Aggregate(aggregate) => {
                self.out.byte(3);
                self.aggregate(aggregate)
            }
        }
    }

    fn scope(&self) -> Resource {
        *self.scopes.last().expect("there is always the resource of the query")
    }
    fn within(
        &mut self,
        resource: Resource,
        describe: impl FnOnce(&mut Self) -> Written,
    ) -> Written {
        self.scopes.push(resource);
        let result = describe(self);
        self.scopes.pop();
        result
    }
    fn path_names(&mut self, path: &[Atom]) {
        self.out.number(path.len() as u64);
        path.iter().for_each(|name| self.out.atom(*name));
    }
    /// The resource at the end of a path, with everything on the way.
    fn walk(&mut self, from: Resource, path: &[Atom]) -> Result<Resource, Reason> {
        path.iter().try_fold(from, |resource, name| {
            let relationship = resource.relationship(*name);
            self.relationship(resource, relationship.ok_or("it has an unknown relationship")?)
        })
    }
    /// What decides which records are related. The definition itself is a part of [`definition`].
    fn relationship(
        &mut self,
        source: Resource,
        relationship: &Relationship,
    ) -> Result<Resource, Reason> {
        let name = relationship.name;
        let destination = relationship
            .try_destination()
            .ok_or_else(|| format!("the resource of the relationship `{name}` is not known"))?;
        self.uses.insert(destination);
        self.depends_on_reader = true;
        if !self.described.insert((source, "relationship", name)) {
            return Ok(destination);
        }
        if relationship.manual.is_some() {
            return Err(format!("the relationship `{name}` is manual").into());
        }
        let is_sorted = relationship.sort.is_some() || relationship.default_sort.is_some();
        if is_sorted && (relationship.limit.is_some() || relationship.from_many) {
            return Err(format!("the relationship `{name}` depends on a sort").into());
        }
        if let Some(path) = &relationship.through_path {
            self.walk(source, path)?;
        }
        if let Some(through) = &relationship.through {
            let through = through.get();
            self.uses.insert(through);
            self.action(through, None)?;
        }
        if let Some(filter) = &relationship.filter {
            let outer = std::mem::replace(&mut self.scopes, vec![source, destination]);
            let result = self.expr_of_definition(filter);
            self.scopes = outer;
            result?;
        }
        self.out.map(&relationship.read_action_arguments)?;
        self.out.map(&relationship.context)?;
        self.action(destination, relationship.read_action)?;
        Ok(destination)
    }
    /// What an action adds to the records that are read for something else.
    fn action(&mut self, resource: Resource, name: Option<Atom>) -> Written {
        let action = match name {
            Some(name) => resource.action(name),
            None => resource.primary_action(ActionType::Read),
        };
        let action = action.ok_or_else(|| format!("{resource:?} can not be read"))?;
        if !self.described.insert((resource, "action", action.name)) {
            return Ok(());
        }
        let can_do_anything = |step: &ActionStep| match step {
            ActionStep::Preparation(preparation) => !only_sorts(resource, preparation),
            ActionStep::PipeThrough(_) => true,
            _ => false,
        };
        let problem = if action.manual.is_some() {
            "is manual"
        } else if action.modify_query.is_some() {
            "has `modify_query`"
        } else if action.steps.iter().any(can_do_anything)
            || !resource.preparations(ActionType::Read).all(|each| only_sorts(resource, each))
        {
            "has a preparation that can do anything"
        } else {
            let outer = std::mem::replace(&mut self.scopes, vec![resource]);
            let mut filters = action.filter.iter().chain(resource.base_filter());
            let result = filters.try_for_each(|filter| self.expr_of_definition(filter));
            self.scopes = outer;
            return result;
        };
        Err(format!("the action `{}` of {resource:?} {problem}", action.name).into())
    }
    fn expr_of_definition(&mut self, expr: &Expr) -> Written {
        let resolved = self.resolve(expr)?;
        self.expr(&resolved)
    }
}

/// A context without what is shared by all actions of a request, such as its id and the address of the client. The
/// data layers do not look at it, except for what Ash itself puts there.
fn without_shared(context: &Map) -> Map {
    const OF_ASH: [&str; 3] = ["private", "multitenancy", "as_of"];
    let mut context = context.clone();
    let Some(shared) = context.remove_name("shared") else { return context };
    let mut kept = Map::new();
    for (name, value) in shared.as_map().into_iter().flat_map(Map::iter) {
        if name.as_text().is_some_and(|name| OF_ASH.contains(&name)) {
            kept.insert(name.clone(), value.clone());
        } else if context.get(name) == Some(value) {
            // Ash also puts it next to what is not shared.
            context.remove(name);
        }
    }
    context.with("shared", kept)
}

/// Whether it is like `prepare build(sort: [name: :asc])`, with attributes. What it loads does not matter for others.
fn only_sorts(resource: Resource, preparation: &PreparationDef) -> bool {
    let PreparationDef { preparation, where_, .. } = preparation;
    let options = preparation.opts();
    let options = options.get("options").and_then(Value::as_keyword);
    let is_attribute = |name: &Atom| resource.attribute(*name).is_some();
    let is_known = |(name, value): &(Atom, Value)| match (name.as_str(), value) {
        ("load", _) => true,
        ("sort", Value::Atom(name)) => is_attribute(name),
        ("sort", Value::Keyword(sort)) => sort.keys().all(|name| is_attribute(&name)),
        ("sort", Value::List(names)) => {
            names.iter().all(|name| name.as_atom().is_some_and(|name| is_attribute(&name)))
        }
        _ => false,
    };
    preparation.name().as_str() == "Ash.Resource.Preparation.Build"
        && where_.is_empty()
        && options.is_some_and(|options| options.iter().all(is_known))
}

/// Everything in the definition of a resource that decides what its records are like, so that two versions of a
/// program do not read what the other has kept.
fn definition(resource: Resource) -> Hash {
    static KNOWN: LazyLock<RwLock<HashMap<Resource, Hash>>> = LazyLock::new(RwLock::default);
    if let Some(known) = KNOWN.read().get(&resource) {
        return *known;
    }
    let mut hash = Sha256::new();
    let mut described = HashSet::new();
    let mut open = vec![resource];
    while let Some(resource) = open.pop() {
        if !described.insert(resource) {
            continue;
        }
        hash.update(format!("{:?} {:?}\n", resource, resource.base_filter()));
        for each in resource.preparations(ActionType::Read) {
            hash.update(format!("{} {:?}\n", each.preparation.name(), each.preparation.opts()));
        }
        for attribute in resource.attributes() {
            let (type_, constraints) = (&attribute.type_, &attribute.constraints);
            hash.update(format!("{} {} {constraints:?}\n", attribute.name, type_.name()));
            open.extend(embedded(type_));
        }
        for relationship in resource.relationships() {
            let Relationship { name, source_attribute, destination_attribute, filter, .. } =
                relationship;
            hash.update(format!(
                "{name} {source_attribute:?} {destination_attribute:?} {filter:?}\n"
            ));
        }
        for action in resource.actions().iter().filter(|action| action.type_ == ActionType::Read) {
            hash.update(format!("{} {:?}\n", action.name, action.filter));
        }
    }
    let hash = hash.finalize().into();
    KNOWN.write().insert(resource, hash);
    hash
}
fn embedded(type_: &TypeRef) -> Option<Resource> {
    match type_ {
        TypeRef::Module(module) => module.embedded_resource(),
        TypeRef::Array(item) => embedded(item),
    }
}
/// A field of the result that should not be seen in a store outside of the process.
pub(crate) fn sensitive_field(FinalRead { query, calculations }: FinalRead<'_>) -> Option<String> {
    let resource = query.resource;
    // Other data layers return all attributes, whatever was selected.
    let selects = can(resource, Feature::Select);
    let is_read = |name: &Atom| !selects || query.select.iter().flatten().any(|read| read == name);
    let attribute = resource.attributes().iter().find(|attribute| {
        let is_sensitive =
            attribute.sensitive || has_sensitive_parts(&attribute.type_, &mut vec![]);
        is_sensitive && is_read(&attribute.name)
    });
    let aggregate = query.aggregates.values().find(|aggregate| aggregate.sensitive);
    let calculation = calculations.iter().find(|(calculation, _)| calculation.sensitive);
    let named = |name: &Value| name.as_text().unwrap_or("a calculation").to_owned();
    (attribute.map(|attribute| attribute.name.to_string()))
        .or_else(|| aggregate.map(|aggregate| named(&aggregate.name)))
        .or_else(|| calculation.map(|(calculation, _)| named(&calculation.name)))
}
fn has_sensitive_parts(type_: &TypeRef, seen: &mut Vec<Resource>) -> bool {
    let Some(resource) = embedded(type_).filter(|resource| !seen.contains(resource)) else {
        return false;
    };
    seen.push(resource);
    !resource.sensitive_fields().is_empty()
        || resource.attributes().iter().any(|each| has_sensitive_parts(&each.type_, seen))
}
