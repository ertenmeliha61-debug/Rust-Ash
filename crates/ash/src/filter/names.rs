//! Looking up names of fields, relationships, functions and operators.

use super::HydrateContext;
use super::parse::InputName;
use crate::data_layer::{DataLayer, Feature};
use crate::error::{AshError, ErrorKind};
use crate::expr::{FunctionRef, Operator, Ref};
use crate::resource::{AggregateDef, Attribute, CalculationDef, Relationship, RelationshipType};
use crate::types::TypeRef;
use crate::{Atom, Expr, Keyword, Resource, Result, Value};
use std::sync::Arc;

/// The resource that names are looked up on, and the scopes around it.
#[derive(Clone)]
pub(super) struct Scope<'a> {
    pub context: &'a HydrateContext,
    pub resource: Option<Resource>,
    /// The resource that the filter, or the innermost `exists`, is about.
    pub root: Option<Resource>,
    /// The relationships from `root` to `resource`.
    pub path: Vec<Atom>,
    /// What `parent(..)` refers to, innermost first.
    pub parents: Vec<Option<Resource>>,
    data_layer: Option<&'static dyn DataLayer>,
}

impl<'a> Scope<'a> {
    pub fn new(context: &'a HydrateContext) -> Self {
        Scope {
            context,
            resource: context.resource,
            root: context.root_resource.or(context.resource),
            path: vec![],
            parents: context.parent_stack.iter().copied().map(Some).collect(),
            data_layer: context.data_layer,
        }
    }
    /// The scope inside of an `exists` on `resource`.
    pub fn enter(&self, resource: Resource) -> Self {
        let mut parents = vec![self.root];
        parents.extend(&self.parents);
        Scope {
            context: self.context,
            resource: Some(resource),
            root: Some(resource),
            path: vec![],
            parents,
            data_layer: Some(resource.data_layer()),
        }
    }
    /// The scope inside of a `parent`, or `None` when the parent is not known yet.
    pub fn leave(&self) -> Option<Self> {
        let (parent, parents) = self.parents.split_first()?;
        Some(Scope {
            context: self.context,
            resource: *parent,
            root: *parent,
            path: vec![],
            parents: parents.to_vec(),
            data_layer: self.data_layer,
        })
    }
    /// The scope of a statement about a related resource.
    pub fn at(&self, path: &[Atom], resource: Resource) -> Self {
        let mut scope = self.clone();
        scope.path.extend(path);
        scope.resource = Some(resource);
        scope
    }
    pub fn on(&self, resource: Option<Resource>) -> Self {
        Scope { resource, ..self.clone() }
    }
    pub fn public(&self) -> bool {
        self.context.public
    }

    fn lookup<T>(
        &self,
        name: &str,
        find: impl Fn(Resource, Atom) -> Option<T>,
        is_public: impl Fn(&T) -> bool,
    ) -> Option<T> {
        let resource = self.resource?;
        let transformed = (self.context.ref_transformer.as_ref())
            .and_then(|transform| transform(resource, InputName::Field(name)));
        // Never interns names, they may come from user input.
        let name = transformed.or_else(|| Atom::existing(name))?;
        find(resource, name).filter(|found| !self.public() || is_public(found))
    }
    pub fn attribute(&self, name: &str) -> Option<&'static Arc<Attribute>> {
        self.lookup(name, |r, name| r.attribute(name), |a| a.public)
    }
    pub fn calculation(&self, name: &str) -> Option<&'static Arc<CalculationDef>> {
        self.lookup(name, |r, name| r.calculation(name), |c| c.public)
    }
    pub fn aggregate(&self, name: &str) -> Option<&'static Arc<AggregateDef>> {
        self.lookup(name, |r, name| r.aggregate(name), |a| a.public)
    }
    pub fn relationship(&self, name: &str) -> Option<&'static Arc<Relationship>> {
        self.lookup(name, |r, name| r.relationship(name), |r| r.public)
    }
    pub fn is_field(&self, name: &str) -> bool {
        self.attribute(name).is_some()
            || self.aggregate(name).is_some()
            || self.calculation(name).is_some()
            || self.relationship(name).is_some()
    }
    /// The resource at the end of a path of relationships that may be used here.
    pub fn related(&self, path: &[Atom]) -> Option<Resource> {
        match path.split_first() {
            None => self.resource,
            Some((name, rest)) => {
                let destination = self.relationship(name)?.destination();
                self.on(Some(destination)).related(rest)
            }
        }
    }

    /// A built in function, or one of the data layer.
    pub fn function(&self, name: &str) -> Option<FunctionRef> {
        crate::expr::function::builtin(name)
            .or_else(|| {
                let resource = self.resource?;
                let functions = resource.data_layer().functions(resource);
                functions.into_iter().find(|f| f.name().as_str() == name)
            })
            .filter(|f| !self.public() || !f.private())
    }
    pub fn predicate_function(&self, name: &str) -> Option<FunctionRef> {
        self.function(name).filter(|f| f.predicate())
    }

    fn data_layer(&self) -> Option<&'static dyn DataLayer> {
        self.data_layer.or_else(|| self.resource.map(|r| r.data_layer()))
    }
    pub fn data_layer_name(&self) -> String {
        self.data_layer().map(|d| d.name().to_string()).unwrap_or_else(|| "nil".into())
    }
    /// Whether the data layer supports an operator or function in filters.
    pub fn can_filter(&self, expr: &Expr) -> bool {
        let (Some(resource), Some(data_layer), false) =
            (self.resource, self.data_layer(), self.context.eval)
        else {
            return true;
        };
        match expr {
            Expr::Op(op) => data_layer.can(resource, Feature::FilterOperator(op.op)),
            Expr::Function(call) => data_layer.can(resource, Feature::FilterFunction(call.func)),
            Expr::Custom(_) => data_layer.can(resource, Feature::FilterCustomExpression),
            _ => true,
        }
    }
}

pub(super) fn no_such_field(name: impl Into<Value>, resource: Option<Resource>) -> AshError {
    AshError::new(ErrorKind::NoSuchField).with("field", name).with("resource", resource)
}
pub(super) fn invalid_value(value: impl Into<Value>, message: impl Into<String>) -> AshError {
    AshError::new(ErrorKind::InvalidFilterValue).value(value).message(message)
}

/// An operator by its symbol, name or alias, such as `==`, `eq` or `equals`.
pub(crate) fn operator(name: &str) -> Option<Operator> {
    match name {
        "equals" => Some(Operator::Eq),
        "not_equals" => Some(Operator::NotEq),
        "gt" => Some(Operator::GreaterThan),
        "lt" => Some(Operator::LessThan),
        "gte" => Some(Operator::GreaterThanOrEqual),
        "lte" => Some(Operator::LessThanOrEqual),
        name => Operator::ALL.into_iter().find(|o| o.symbol() == name || o.name().as_str() == name),
    }
}

/// Checks that the paths of refs, relative to `resource`, are filterable, and that the data layer
/// can join everything that is used by the single expression `context`.
pub(super) fn validate_refs(
    refs: &[Ref],
    resource: Option<Resource>,
    context: &Expr,
) -> Result<()> {
    let Some(resource) = resource else { return Ok(()) };
    let mut used: Vec<Resource> = vec![];
    for reference in refs {
        let mut current = resource;
        for name in &reference.relationship_path {
            let relationship = current.relationship(*name).ok_or_else(|| {
                AshError::new(ErrorKind::NoSuchQueryRelationship)
                    .resource(current)
                    .with("relationship", *name)
            })?;
            if !relationship.filterable {
                return Err(format!(
                    "{current:?}.{name} has been configured as filterable?: false"
                )
                .into());
            }
            if !crate::data_layer::can(current, Feature::FilterRelationship(relationship)) {
                return Err(format!("{current:?}.{name} is not filterable").into());
            }
            let through = (relationship.type_ == RelationshipType::ManyToMany)
                .then(|| relationship.through());
            current = relationship.destination();
            for resource in through.into_iter().chain([current]) {
                if !used.contains(&resource) {
                    used.push(resource);
                }
            }
        }
    }
    let invalid = |message: &str| {
        Err(AshError::new(ErrorKind::InvalidExpression)
            .with("expression", Value::expr(context.clone()))
            .message(message))
    };
    let Some(data_layer) = used.first().map(|r| r.data_layer().name()) else { return Ok(()) };
    if used.iter().any(|r| r.data_layer().name() != data_layer) {
        return invalid("cannot access multiple data layers within a single expression");
    }
    let joinable = used.iter().all(|resource| {
        used.iter()
            .filter(|other| *other != resource)
            .all(|other| crate::data_layer::can(*resource, Feature::Join(*other)))
    });
    if !joinable {
        return invalid(
            "cannot access multiple resources for a data layer that can't be joined from within a single expression",
        );
    }
    Ok(())
}

/// Input may only reach public attributes, so every key of a path that goes into an embedded
/// resource must be a public attribute of it. Map keys are not attributes, so maps and their fields
/// take any path.
pub(super) fn check_public_path(attribute: &Attribute, path: &Expr) -> Result<()> {
    let keys = match path {
        Expr::Value(Value::List(keys))
            if keys.iter().all(|k| k.as_text().is_some() || k.as_int().is_some()) =>
        {
            keys
        }
        path => {
            return Err(invalid_value(
                path.clone(),
                "the path of `get_path` in filter input must be a list of keys",
            ));
        }
    };
    match private_path_key(&attribute.type_, &attribute.constraints, keys) {
        None => Ok(()),
        Some((key, resource)) => Err(no_such_field(key, Some(resource))),
    }
}
fn private_path_key(
    type_: &TypeRef,
    constraints: &Keyword,
    path: &[Value],
) -> Option<(Value, Resource)> {
    let (key, rest) = path.split_first()?;
    let module = match type_ {
        TypeRef::Array(inner) => {
            let items = constraints.get_keyword("items").cloned().unwrap_or_default();
            let path = if key.as_int().is_some() { rest } else { path };
            return private_path_key(inner, &items, path);
        }
        TypeRef::Module(module) => *module,
    };
    if let Some(new_type) = module.new_type() {
        let constraints = new_type.type_constraints(constraints, &new_type.subtype_constraints());
        return private_path_key(&new_type.subtype_of(), &constraints, path);
    }
    if let Some(resource) = module.embedded_resource() {
        let attribute =
            key.as_text().and_then(Atom::existing).and_then(|name| resource.public_attribute(name));
        return match attribute {
            Some(attribute) => private_path_key(&attribute.type_, &attribute.constraints, rest),
            None => Some((key.clone(), resource)),
        };
    }
    if type_.is("union") {
        let types = constraints.get_keyword("types")?;
        return types.iter().find_map(|(_, config)| {
            let (type_, constraints) = member_type(config)?;
            private_path_key(&type_, &constraints, path)
        });
    }
    let fields = constraints.get_keyword("fields")?;
    let (_, config) = fields.iter().find(|(name, _)| Some(name.as_str()) == key.as_text())?;
    let (type_, constraints) = member_type(config)?;
    private_path_key(&type_, &constraints, rest)
}
/// The type and constraints in the configuration of a field of a map, or a member of a union.
pub(crate) fn member_type(config: &Value) -> Option<(TypeRef, Keyword)> {
    let config = config.as_keyword()?;
    let type_ = as_type(config.get("type")?)?;
    Some((type_, config.get_keyword("constraints").cloned().unwrap_or_default()))
}
/// A type used as a value: the type itself, or its name.
pub(crate) fn as_type(value: &Value) -> Option<TypeRef> {
    match value {
        Value::Type(type_) => Some(type_.clone()),
        Value::Atom(name) => crate::types::get_type(name),
        Value::Tuple(parts) => match &parts[..] {
            [Value::Atom(array), inner] if *array == "array" => as_type(inner).map(TypeRef::array),
            _ => None,
        },
        _ => None,
    }
}
