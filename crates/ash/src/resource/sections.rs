//! The sections of data layers and extensions.

use super::{DslEntity, DslSection, Extension, ResourceDsl};
use crate::data_layer::DataLayer;
use crate::domain::DomainDsl;
use crate::types::{ConstraintSpec, constraints};
use crate::{Atom, Keyword, Value};
use indexmap::IndexMap;

/// Describes a section, so that its contents are checked, and options that are not given have their
/// default value, also when the whole section is missing. Required options have to be given when the
/// section is.
///
/// ```
/// use ash::resource::{EntitySpec, SectionSpec};
/// use ash::types::{ConstraintKind, ConstraintSpec};
///
/// let audit = SectionSpec::new("audit")
///     .option(ConstraintSpec::new("log?", ConstraintKind::Bool, "Whether to log").default(true))
///     .entity(
///         EntitySpec::new("track", &["field"])
///             .option(ConstraintSpec::new("field", ConstraintKind::Atom, "The field").required())
///             .option(ConstraintSpec::new("as", ConstraintKind::Atom, "Its name in the log")),
///     );
/// ```
///
/// This allows for `audit { log? false  track :title  track :body, as: :text }`.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionSpec {
    pub name: Atom,
    pub options: Vec<ConstraintSpec>,
    pub entities: Vec<EntitySpec>,
    pub sections: Vec<SectionSpec>,
}
impl SectionSpec {
    pub fn new(name: impl Into<Atom>) -> Self {
        SectionSpec { name: name.into(), options: vec![], entities: vec![], sections: vec![] }
    }
    pub fn option(mut self, option: ConstraintSpec) -> Self {
        self.options.push(option);
        self
    }
    pub fn entity(mut self, entity: EntitySpec) -> Self {
        self.entities.push(entity);
        self
    }
    /// A nested section.
    pub fn section(mut self, section: SectionSpec) -> Self {
        self.sections.push(section);
        self
    }
}

/// Describes something that a section can contain any number of.
#[derive(Clone, Debug, PartialEq)]
pub struct EntitySpec {
    pub name: Atom,
    /// The options that can be given without their name, in this order. They end up in
    /// [`DslEntity::options`], like all others.
    pub args: Vec<Atom>,
    pub options: Vec<ConstraintSpec>,
    pub entities: Vec<EntitySpec>,
}
impl EntitySpec {
    pub fn new(name: impl Into<Atom>, args: &[&str]) -> Self {
        let args = args.iter().map(|arg| Atom::new(arg)).collect();
        EntitySpec { name: name.into(), args, options: vec![], entities: vec![] }
    }
    pub fn option(mut self, option: ConstraintSpec) -> Self {
        self.options.push(option);
        self
    }
    /// A nested entity.
    pub fn entity(mut self, entity: EntitySpec) -> Self {
        self.entities.push(entity);
        self
    }
}

impl DslSection {
    pub fn option(&self, name: impl Into<Atom>) -> Option<&Value> {
        self.options.get(name)
    }
    /// A nested section.
    pub fn section(&self, name: impl Into<Atom>) -> Option<&DslSection> {
        self.sections.get(&name.into())
    }
    /// The entities with this name.
    pub fn entities(&self, name: impl Into<Atom>) -> impl Iterator<Item = &DslEntity> {
        named(&self.entities, name.into())
    }
}
impl DslEntity {
    pub fn option(&self, name: impl Into<Atom>) -> Option<&Value> {
        self.options.get(name)
    }
    /// The nested entities with this name.
    pub fn entities(&self, name: impl Into<Atom>) -> impl Iterator<Item = &DslEntity> {
        named(&self.entities, name.into())
    }
}
fn named(entities: &[DslEntity], name: Atom) -> impl Iterator<Item = &DslEntity> {
    entities.iter().filter(move |entity| entity.name == name)
}

macro_rules! section_access {
    ($type_:ty) => {
        impl $type_ {
            /// A section of the data layer or an extension.
            pub fn section(&self, name: impl Into<Atom>) -> Option<&DslSection> {
                self.sections.get(&name.into())
            }
            /// An option of a section of the data layer or an extension.
            pub fn section_option(
                &self,
                section: impl Into<Atom>,
                option: impl Into<Atom>,
            ) -> Option<&Value> {
                self.section(section)?.option(option)
            }
        }
    };
}
section_access!(ResourceDsl);
section_access!(DomainDsl);

/// What is wrong, and where.
pub(super) type Problem = (Vec<Atom>, String);

/// Checks the sections of a definition, and completes the ones that are described.
pub(super) fn complete(
    sections: &mut IndexMap<Atom, DslSection>,
    data_layer: Option<&dyn DataLayer>,
    extensions: &[&'static dyn Extension],
) -> Result<(), Problem> {
    let mut specs = data_layer.map(|d| d.section_specs()).unwrap_or_default();
    specs.extend(extensions.iter().flat_map(|e| e.section_specs()));
    let mut known = data_layer.map(|d| d.sections()).unwrap_or_default();
    known.extend(extensions.iter().flat_map(|e| e.sections()));
    known.extend(specs.iter().map(|spec| spec.name));
    if let Some(section) = sections.keys().find(|section| !known.contains(section)) {
        let nobody = if data_layer.is_some() {
            "neither the data layer nor any extension"
        } else {
            "no extension"
        };
        return Err((vec![*section], format!("{nobody} has a section named `{section}`")));
    }
    specs.iter().try_for_each(|spec| complete_section(sections, spec, &[]))
}

fn complete_section(
    sections: &mut IndexMap<Atom, DslSection>,
    spec: &SectionSpec,
    path: &[Atom],
) -> Result<(), Problem> {
    let path = [path, &[spec.name]].concat();
    let is_given = sections.contains_key(&spec.name);
    let section = sections.entry(spec.name).or_default();
    if !is_given {
        let defaults: Vec<ConstraintSpec> =
            spec.options.iter().filter(|option| !option.required).cloned().collect();
        section.options = validate(&defaults, Keyword::new(), &path)?;
    } else {
        section.options =
            take_entities(&mut section.options, &mut section.entities, &spec.entities);
        section.options = validate(&spec.options, std::mem::take(&mut section.options), &path)?;
        complete_entities(&mut section.entities, &spec.entities, &spec.options, &path)?;
        let unknown =
            section.sections.keys().find(|n| !spec.sections.iter().any(|s| s.name == **n));
        if let Some(unknown) = unknown {
            return Err((path, format!("there is no section named `{unknown}`")));
        }
    }
    spec.sections.iter().try_for_each(|spec| complete_section(&mut section.sections, spec, &path))
}

/// Entities with a single value look like options.
fn take_entities(
    options: &mut Keyword,
    entities: &mut Vec<DslEntity>,
    specs: &[EntitySpec],
) -> Keyword {
    let is_entity = |name: Atom| specs.iter().any(|spec| spec.name == name);
    let (single, options): (Vec<_>, Vec<_>) =
        std::mem::take(options).into_iter().partition(|(name, _)| is_entity(*name));
    entities.splice(
        0..0,
        single.into_iter().map(|(name, value)| DslEntity {
            name,
            args: vec![value],
            options: Keyword::new(),
            entities: vec![],
        }),
    );
    Keyword(options)
}
fn complete_entities(
    entities: &mut [DslEntity],
    specs: &[EntitySpec],
    options: &[ConstraintSpec],
    path: &[Atom],
) -> Result<(), Problem> {
    for entity in entities {
        let path = [path, &[entity.name]].concat();
        let Some(spec) = specs.iter().find(|spec| spec.name == entity.name) else {
            if options.iter().any(|option| option.name == entity.name) {
                return Err((path, format!("`{}` is given more than once", entity.name)));
            }
            let names: Vec<String> = specs.iter().map(|spec| format!("`{}`", spec.name)).collect();
            let expected = match names.is_empty() {
                true => String::new(),
                false => format!(", expected one of: {}", names.join(", ")),
            };
            return Err((path, format!("there is nothing named `{}`{expected}", entity.name)));
        };
        if entity.args.len() > spec.args.len() {
            let message = format!(
                "expected at most {} arguments, got {}: {:?}",
                spec.args.len(),
                entity.args.len(),
                Value::from(entity.args.clone())
            );
            return Err((path, message));
        }
        let options = take_entities(&mut entity.options, &mut entity.entities, &spec.entities);
        let args = spec.args.iter().copied().zip(std::mem::take(&mut entity.args));
        let given = Keyword(args.chain(options).collect());
        entity.options = validate(&spec.options, given, &path)?;
        complete_entities(&mut entity.entities, &spec.entities, &spec.options, &path)?;
    }
    Ok(())
}
fn validate(specs: &[ConstraintSpec], options: Keyword, path: &[Atom]) -> Result<Keyword, Problem> {
    constraints::validate(specs, options).map_err(|message| (path.to_vec(), message))
}
