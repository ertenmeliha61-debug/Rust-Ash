//! Domains and resources: what the actions are about.

use crate::blueprint::{self as doc, Field, Labels, Node, Problem, Relationship, Source};
use crate::features;
use crate::known::Known;
use crate::logic;
use crate::phrases::{self, Text};
use crate::text;
use ash::data_layer::{Feature, can};
use ash::resource::{
    AggregateDef, AggregateKind, AggregateTarget, Attribute, CalculationDef, Identity,
    Relationship as Definition, RelationshipType,
};
use ash::{Domain, Resource};

pub(crate) fn domain(domain: &Domain) -> doc::Domain {
    doc::Domain {
        id: domain.name().to_string(),
        name: text::last_segment(&domain.name()).to_owned(),
        labels: domain.dsl.labels.clone().into(),
        description: domain.dsl.description.clone(),
        resources: domain.resources().iter().map(|resource| resource.name().to_string()).collect(),
    }
}

/// What the verifiers have found. Actions only write it to the log, when they are used.
pub(crate) fn problems(known: &Known) -> Vec<Problem> {
    let of_domains = known.domains.iter().map(|domain| (None, domain.verification()));
    let of_resources = known.resources.iter().map(|resource| {
        let id = resource.name().to_string();
        (Some(id), resource.verification())
    });
    let all = of_domains.chain(of_resources);
    // Nobody notices a rule that never applies otherwise.
    let found = all.flat_map(|(resource, report)| {
        let errors = report.errors.iter().map(|error| error.message_text());
        let messages = errors.chain(report.wrong_names().cloned());
        messages.map(move |message| Problem::mistake(resource.clone(), Text::Own(message)))
    });
    let never_atomic = known.resources.iter().flat_map(|resource| never_atomic(*resource));
    found.chain(never_atomic).collect()
}
/// Updates that fail in any case: they have to be atomic, but an identity has to be looked up before them. No
/// verifier says that, neither here nor in the original.
fn never_atomic(resource: Resource) -> impl Iterator<Item = Problem> {
    let is_checked = |identity: &&Identity| {
        let has_domain = resource.domain().is_some();
        identity.pre_check_with.is_some() || (identity.pre_check && has_domain)
    };
    // Other data layers do not try it atomically.
    let has_atomic = can(resource, Feature::UpdateQuery) && can(resource, Feature::ExprError);
    let identity = resource.identities().iter().find(is_checked).filter(|_| has_atomic);
    let actions = resource
        .actions()
        .iter()
        .filter(|action| action.is_update_like() && action.require_atomic && !action.is_manual());
    actions.zip(std::iter::repeat(identity)).filter_map(move |(action, identity)| {
        let (action, identity) = (action.name, identity?.name);
        let values =
            [("action", action.to_string().into()), ("identity", identity.to_string().into())];
        let message = phrases::NEVER_ATOMIC.with(values);
        Some(Problem::mistake(Some(resource.name().to_string()), message))
    })
}

pub(crate) fn resource(known: &Known, resource: Resource) -> doc::Resource {
    let domain = known.domains.iter().find(|domain| domain.resources().contains(&resource));
    let source = resource.dsl.source.map(|file| Source {
        file: file.to_owned(),
        line: resource.dsl.line.unwrap_or(1),
        code: None,
    });
    let attributes = resource.attributes().iter().map(|a| attribute(resource, a));
    let calculations = resource.calculations().iter().map(|c| calculation(known, resource, c));
    let aggregates = resource.aggregates().iter().map(|a| aggregate(resource, a));
    let (states, notes) = features::of_resource(resource);
    doc::Resource {
        id: resource.name().to_string(),
        name: text::last_segment(&resource.name()).to_owned(),
        api_name: known.api.of_resource(resource).map(|exposed| exposed.name.clone()),
        domain: domain.map(|domain| domain.name().to_string()),
        labels: resource.dsl.labels.clone().into(),
        description: resource.description().map(str::to_owned),
        data_layer: text::last_segment(&resource.data_layer().name()).to_owned(),
        source,
        fields: attributes.chain(calculations).chain(aggregates).collect(),
        relationships: resource.relationships().iter().filter_map(relationship).collect(),
        states,
        notes,
    }
}

fn attribute(resource: Resource, attribute: &Attribute) -> Field {
    Field {
        name: attribute.name.to_string(),
        kind: "attribute",
        type_: text::type_name(&attribute.type_, &attribute.constraints),
        public: attribute.public,
        primary_key: attribute.primary_key,
        optional: attribute.allow_nil,
        sensitive: resource.is_sensitive(attribute.name),
        default: attribute.default.as_ref().filter(|_| !attribute.sensitive).map(text::default),
        constraints: text::constraints(&attribute.type_, &attribute.constraints),
        expression: None,
        logic: vec![],
        unseen: 0,
        labels: Labels::of(&attribute.name, &attribute.labels),
        description: attribute.description.clone(),
    }
}
fn calculation(known: &Known, resource: Resource, calculation: &CalculationDef) -> Field {
    let module = &calculation.calculation;
    let expression = module.opts().get("expr").map(text::value);
    // For a function, the code says it.
    let code = || calculation.location?.code.map(str::to_owned);
    // One that an extension has added has a description instead, and nobody knows the name of its type.
    let is_added = calculation.location.is_none() && calculation.description.is_some();
    let name = || text::words(module.name().as_str()).filter(|_| !is_added);
    Field {
        name: calculation.name.to_string(),
        kind: "calculation",
        type_: text::type_name(&calculation.type_, &calculation.constraints),
        public: calculation.public,
        primary_key: false,
        optional: calculation.allow_nil,
        sensitive: resource.is_sensitive(calculation.name),
        default: None,
        constraints: text::constraints(&calculation.type_, &calculation.constraints),
        logic: match &expression {
            Some(_) => vec![],
            None => logic_of(known, resource, calculation),
        },
        // Counted with those of the actions.
        unseen: 0,
        expression: expression.or_else(code).or_else(name),
        labels: Labels::of(&calculation.name, &calculation.labels),
        description: calculation.description.clone(),
    }
}
fn logic_of(known: &Known, resource: Resource, calculation: &CalculationDef) -> Vec<Node> {
    let id = format!("{}.{}", resource.name(), calculation.name);
    let own = logic::of_code(known, calculation.location.map(Into::into).as_ref(), &id);
    match own.is_empty() {
        true => {
            let near = calculation.location.map(|location| location.file).or(resource.dsl.source);
            logic::of_type(known, near, calculation.calculation.name().as_str(), &id)
        }
        false => own,
    }
}
pub(crate) fn aggregate(resource: Resource, aggregate: &AggregateDef) -> Field {
    let (type_, constraints) = match resource.aggregate_type(aggregate) {
        Ok((type_, constraints)) => {
            let name = text::type_name(&type_, &constraints);
            // What each number has to be says nothing about all of them together.
            match aggregate.kind {
                AggregateKind::Sum => (name, vec![]),
                _ => (name, text::constraints(&type_, &constraints)),
            }
        }
        Err(_) => (Text::own(aggregate.kind.as_str()), vec![]),
    };
    Field {
        name: aggregate.name.to_string(),
        kind: "aggregate",
        type_,
        public: aggregate.public,
        primary_key: false,
        // Only a number of records is always there.
        optional: aggregate.default.is_none()
            && !["count", "exists"].contains(&aggregate.kind.as_str()),
        sensitive: resource.is_sensitive(aggregate.name),
        default: aggregate.default.as_ref().filter(|_| !aggregate.sensitive).map(text::default),
        constraints,
        expression: Some(over(aggregate)),
        logic: vec![],
        unseen: 0,
        labels: Labels::of(&aggregate.name, &aggregate.labels),
        description: aggregate.description.clone(),
    }
}
/// `sum(items.price)`, with its filter.
fn over(aggregate: &AggregateDef) -> String {
    let mut path = match &aggregate.target {
        AggregateTarget::Relationship(path) => {
            path.iter().map(|name| name.to_string()).collect::<Vec<_>>().join(".")
        }
        AggregateTarget::Resource(resource) => {
            let name = resource.try_get().map(|resource| resource.name());
            name.map(|name| text::last_segment(&name).to_owned()).unwrap_or_default()
        }
    };
    if let Some(field) = &aggregate.field {
        path = format!("{path}.{field}");
    }
    let filter =
        aggregate.filter.as_ref().map(|filter| format!(", {filter:?}")).unwrap_or_default();
    format!("{}({path}{filter})", aggregate.kind.as_str())
}

fn relationship(relationship: &Definition) -> Option<Relationship> {
    let destination = relationship.try_destination()?;
    let through = relationship.through.and_then(|through| through.try_get());
    let is_plain = relationship.manual.is_none()
        && !relationship.no_attributes
        && relationship.through_path.is_none();
    let (source, target) = (relationship.source_attribute(), relationship.destination_attribute());
    let on = match relationship.type_ {
        RelationshipType::ManyToMany => format!(
            "{source} = {} and {} = {target}",
            relationship.source_attribute_on_join_resource(),
            relationship.destination_attribute_on_join_resource(),
        ),
        _ => format!("{source} = {target}"),
    };
    Some(Relationship {
        name: relationship.name.to_string(),
        type_: relationship.type_.as_str(),
        destination: destination.name().to_string(),
        through: through.map(|through| through.name().to_string()),
        on: is_plain.then_some(on),
        public: relationship.public,
        labels: Labels::of(&relationship.name, &relationship.labels),
        description: relationship.description.clone(),
    })
}
