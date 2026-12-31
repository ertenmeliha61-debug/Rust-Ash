//! The generators: `cargo ash gen ..`.

use crate::definition::Kind;
use crate::labels::Labels;
use crate::name::snake_case;
use crate::{Error, Item, Name, Project, Result, config, domain, extend, resource};

const PRELUDE: &str = "ash::prelude::*";

/// Whether something with this name exists.
fn exists(project: &Project, name: &Name) -> Result<bool> {
    let module = project.modules()?.into_iter().find(|module| {
        module.items.contains(&name.name) && Name::defined_in(&module.path, &name.name) == *name
    });
    Ok(module.is_some())
}
fn assert_new(project: &Project, name: &Name) -> Result<()> {
    if exists(project, name)? {
        return Err(Error::new(format!("`{name}` already exists.")));
    }
    Ok(())
}

// Domains

pub fn domain(project: &mut Project, name: &str, ignore_if_exists: bool) -> Result<()> {
    let name = Name::parse(name, &project.crate_name)?;
    if !ignore_if_exists {
        assert_new(project, &name)?;
    }
    domain::ensure_domain(project, &name)
}

// Resources

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Conflicts {
    /// Keep what exists
    #[default]
    Ignore,
    /// Replace what exists
    Replace,
}
#[derive(Clone, Debug, Default, clap::Args)]
pub struct ResourceOptions {
    /// Attributes, as `name:type`, separated by commas. Can be followed by the modifiers
    /// `primary_key`, `array`, `public`, `sensitive` and `required`: `subject:string:required`
    #[arg(short, long, value_name = "ATTRIBUTES", value_delimiter = ',')]
    pub attribute: Vec<String>,
    /// Relationships, as `type:name:destination`, separated by commas. Can be followed by the
    /// modifiers `public` and `sensitive`, and for `belongs_to` also by `primary_key` and
    /// `required`: `belongs_to:author:accounts::User:required`. The resource in the middle of a
    /// `many_to_many` comes first: `many_to_many:tags:blog::PostTag:blog::Tag`
    #[arg(short, long, value_name = "RELATIONSHIPS", value_delimiter = ',')]
    pub relationship: Vec<String>,
    /// Default actions, separated by commas: `read`, `create`, `update` and `destroy`. `create` and
    /// `update` accept the public attributes that are added
    #[arg(long, value_name = "TYPES", value_delimiter = ',')]
    pub default_actions: Vec<String>,
    /// Add a primary key with a random UUID
    #[arg(short, long, value_name = "NAME")]
    pub uuid_primary_key: Option<String>,
    /// Add a primary key with a UUID that is sorted by time
    #[arg(long, value_name = "NAME", conflicts_with = "uuid_primary_key")]
    pub uuid_v7_primary_key: Option<String>,
    /// Add a primary key with an integer that is counted up
    #[arg(short, long, value_name = "NAME", conflicts_with_all = ["uuid_primary_key", "uuid_v7_primary_key"])]
    pub integer_primary_key: Option<String>,
    /// The domain to add the resource to. Defaults to the one that is named like the module of the
    /// resource: `Support` for `support::Ticket`
    #[arg(short, long)]
    pub domain: Option<String>,
    /// Extensions to add, separated by commas. See `cargo ash extend --help`
    #[arg(short, long, value_name = "EXTENSIONS", value_delimiter = ',')]
    pub extend: Vec<String>,
    /// The base resource to use, as created by `cargo ash gen base-resource`
    #[arg(short, long, value_name = "FRAGMENT")]
    pub base: Option<String>,
    /// Add the timestamps `inserted_at` and `updated_at`
    #[arg(short, long)]
    pub timestamps: bool,
    /// What people call the resource: `ko=..,ja=..,en=..,zh_TW=..,zh_CN=..`. Defaults to an English
    /// name made from its name
    #[arg(long)]
    pub labels: Option<String>,
    /// Do nothing if the resource already exists
    #[arg(long)]
    pub ignore_if_exists: bool,
    /// What to do with attributes, relationships and default actions that already exist
    #[arg(long, value_enum, default_value_t)]
    pub conflicts: Conflicts,
}

/// Creates a resource, or adds to an existing one.
pub fn resource(project: &mut Project, name: &str, options: &ResourceOptions) -> Result<()> {
    let name = Name::parse_nested(name, &project.crate_name)?;
    let is_new = project.definition(&name, &[Kind::Resource])?.is_none();
    if options.ignore_if_exists && !is_new {
        return Ok(());
    }
    if is_new {
        assert_new(project, &name)?;
    }
    let domain = match &options.domain {
        Some(domain) => Name::parse(domain, &project.crate_name)?,
        None => name.parent().ok_or_else(|| {
            Error::new(format!(
                "`{name}` is not in a module that is named like its domain. Use a name like \
                 `support::{name}`, or give the `--domain`."
            ))
        })?,
    };
    // Checks everything before anything is changed
    let base = options.base.as_ref().map(|base| base_resource_name(project, base)).transpose()?;
    let attributes = Attribute::parse_all(&options.attribute)?;
    let relationships: Vec<Relationship> =
        options.relationship.iter().map(|text| Relationship::parse(text)).collect::<Result<_>>()?;
    let primary_key = primary_key(options)?;
    let defaults = default_actions(&options.default_actions, &attributes)?;
    let labels = Labels::or_name(options.labels.as_deref(), &name.name)?;

    domain::ensure_domain(project, &domain)?;
    if is_new {
        let code = format!("resource! {{\n    pub {};\n}}", name.name);
        project.add_exported_item(&name, &[PRELUDE], &code)?;
        let item = project.local_item(&domain)?;
        set_header(project, &name, "domain", &item)?;
    }
    domain::add_resource_reference(project, &domain, &name)?;
    if let Some(base) = base {
        add_fragment(project, &name, &base)?;
    }

    let mut target = Target { project, name: &name, conflicts: options.conflicts };
    if is_new || options.labels.is_some() {
        target.add_unnamed("resource", "labels", &labels.code())?;
    }
    if let Some((key, code)) = primary_key {
        target.add("attributes", resource::ATTRIBUTES, &key, &code)?;
    }
    for attribute in &attributes {
        let type_ = target.type_code(&attribute.type_, attribute.is_array)?;
        let code = format!("attribute :{}, {type_}{}", attribute.name, block(&attribute.options));
        target.add("attributes", resource::ATTRIBUTES, &attribute.name, &code)?;
    }
    if options.timestamps
        && (options.conflicts == Conflicts::Replace
            || !resource::defines_attribute(target.project, &name, "inserted_at")?)
    {
        target.add_unnamed("attributes", "timestamps", "timestamps()")?;
    }
    for relationship in &relationships {
        let mut options = vec![];
        if let Some(through) = &relationship.through {
            options.push(format!("through {}", target.resource_code(through)?));
        }
        options.extend(relationship.options.iter().map(|option| option.to_string()));
        let Relationship { type_, name, destination, .. } = relationship;
        let destination = target.resource_code(destination)?;
        let code = format!("{type_} :{name}, {destination}{}", block(&options));
        target.add("relationships", resource::RELATIONSHIPS, name, &code)?;
    }
    if let Some(code) = defaults {
        target.add_unnamed("actions", "defaults", &code)?;
    }
    extend::extend(project, std::slice::from_ref(&name), &options.extend, None)
}

/// The resource that is generated.
struct Target<'a> {
    project: &'a mut Project,
    name: &'a Name,
    conflicts: Conflicts,
}
impl Target<'_> {
    /// Adds an entry. When there is one with the same name, it depends on the options.
    fn add(&mut self, section: &str, keywords: &[&str], name: &str, code: &str) -> Result<()> {
        let is_defined = match section {
            "attributes" => resource::defines_attribute(self.project, self.name, name)?,
            _ => resource::defines_relationship(self.project, self.name, name)?,
        };
        self.add_entry(section, keywords, is_defined, Some(name), code)
    }
    /// The same for entries without a name.
    fn add_unnamed(&mut self, section: &str, keyword: &str, code: &str) -> Result<()> {
        self.add_entry(section, &[keyword], false, None, code)
    }
    fn add_entry(
        &mut self,
        section: &str,
        keywords: &[&str],
        is_defined: bool,
        name: Option<&str>,
        code: &str,
    ) -> Result<()> {
        let conflicts = self.conflicts;
        self.project.edit(self.name, &[Kind::Resource], |text, resource| {
            let entries = resource.entries(section, keywords);
            let existing = entries.iter().find(|entry| entry.name().as_deref() == name);
            match (existing, conflicts) {
                (Some(existing), Conflicts::Replace) => existing.replace(text, code),
                (Some(_), Conflicts::Ignore) => text.to_owned(),
                // In a fragment, or part of `timestamps()`
                (None, _) if is_defined => text.to_owned(),
                (None, _) => resource.add_to_section(text, section, code),
            }
        })
    }
    /// The code for a type: `:string`, or the path of a type.
    fn type_code(&mut self, type_: &str, is_array: bool) -> Result<String> {
        let is_path = type_.contains("::")
            || type_.contains('.')
            || type_.starts_with(|c: char| c.is_uppercase());
        let code = if is_path { self.item_code(type_)? } else { format!(":{type_}") };
        Ok(if is_array { format!("{{:array, {code}}}") } else { code })
    }
    fn resource_code(&mut self, name: &str) -> Result<String> {
        match self.project.item(name)? {
            Item::External(path) => Ok(path),
            Item::Local(_) => {
                let name = Name::parse_nested(name, &self.project.crate_name)?;
                self.refer(&name)
            }
        }
    }
    fn item_code(&mut self, name: &str) -> Result<String> {
        match self.project.item(name)? {
            Item::External(path) => Ok(path),
            Item::Local(_) => self.refer(&Name::parse(name, &self.project.crate_name)?),
        }
    }
    fn refer(&mut self, name: &Name) -> Result<String> {
        let item = self.project.local_item(name)?;
        let definition = self.project.definition(self.name, &[Kind::Resource])?;
        let module = definition.map(|definition| definition.module).unwrap_or_default();
        self.project.refer(&module, &item)
    }
}
/// `{ allow_nil? false  public? true }`
fn block(options: &[impl AsRef<str>]) -> String {
    match options {
        [] => String::new(),
        options => {
            let options: Vec<&str> = options.iter().map(AsRef::as_ref).collect();
            format!(" {{ {} }}", options.join("  "))
        }
    }
}
/// Splits `a:b::C:d` at the single colons.
fn split(text: &str) -> Vec<String> {
    text.replace("::", "\0").split(':').map(|part| part.replace('\0', "::")).collect()
}
pub(crate) fn is_valid_name(name: &str) -> bool {
    let name = name.strip_suffix(['!', '?']).unwrap_or(name);
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

struct Attribute {
    name: String,
    type_: String,
    is_array: bool,
    is_public: bool,
    options: Vec<&'static str>,
}
impl Attribute {
    fn parse_all(texts: &[String]) -> Result<Vec<Attribute>> {
        texts.iter().map(|text| Attribute::parse(text)).collect()
    }
    fn parse(text: &str) -> Result<Attribute> {
        let parts = split(text);
        let [name, type_, modifiers @ ..] = &parts[..] else {
            return Err(Error::new(format!(
                "Invalid attribute format: {text}. Please use the format `name:type` for each \
                 attribute."
            )));
        };
        if !is_valid_name(name) {
            return Err(Error::new(format!("Invalid attribute name provided: {name}")));
        }
        let (arrays, modifiers): (Vec<&str>, Vec<&str>) =
            modifiers.iter().map(String::as_str).partition(|modifier| *modifier == "array");
        Ok(Attribute {
            name: name.clone(),
            type_: type_.clone(),
            is_array: !arrays.is_empty(),
            is_public: modifiers.contains(&"public"),
            options: attribute_options(&modifiers)?,
        })
    }
}
fn attribute_options(modifiers: &[&str]) -> Result<Vec<&'static str>> {
    let mut options = vec![];
    for modifier in modifiers {
        let option = match *modifier {
            "primary_key" => "primary_key? true",
            "public" => "public? true",
            "required" => "allow_nil? false",
            "sensitive" => "sensitive? true",
            unknown => {
                return Err(Error::new(format!(
                    "Unrecognizeable attribute modifier: `{unknown}`.\n\n\
                     Known modifiers are: primary_key, public, required, sensitive."
                )));
            }
        };
        if !options.contains(&option) {
            options.push(option);
        }
    }
    Ok(options)
}
/// The name of the primary key, and its code.
fn primary_key(options: &ResourceOptions) -> Result<Option<(String, String)>> {
    let keys = [
        ("uuid_primary_key", &options.uuid_primary_key),
        ("uuid_v7_primary_key", &options.uuid_v7_primary_key),
        ("integer_primary_key", &options.integer_primary_key),
    ];
    let Some((keyword, text)) = keys.into_iter().find_map(|(k, text)| Some((k, text.as_ref()?)))
    else {
        return Ok(None);
    };
    let mut parts = text.split(':').filter(|part| !part.is_empty());
    let name = parts.next().unwrap_or_default();
    if !is_valid_name(name) {
        let message = format!("Invalid attribute name provided for `{keyword}`: {name}");
        return Err(Error::new(message));
    }
    let modifiers: Vec<&str> = parts.filter(|modifier| *modifier != "primary_key").collect();
    let options = attribute_options(&modifiers)?;
    Ok(Some((name.to_owned(), format!("{keyword} :{name}{}", block(&options)))))
}

struct Relationship {
    type_: String,
    name: String,
    through: Option<String>,
    destination: String,
    options: Vec<&'static str>,
}
impl Relationship {
    fn parse(text: &str) -> Result<Relationship> {
        let parts = split(text);
        let (type_, name, through, destination, modifiers) = match &parts[..] {
            [type_, name, through, destination, modifiers @ ..] if type_ == "many_to_many" => {
                (type_, name, Some(through.clone()), destination, modifiers)
            }
            [type_, name, destination, modifiers @ ..] => {
                (type_, name, None, destination, modifiers)
            }
            _ => {
                return Err(Error::new(format!(
                    "Invalid relationship format: {text}. Please use the format \
                     `type:name:destination` for each attribute."
                )));
            }
        };
        if !resource::RELATIONSHIPS.contains(&type_.as_str()) {
            return Err(Error::new(format!("Invalid relationship type provided: {type_}")));
        }
        if type_ == "many_to_many" && through.is_none() {
            return Err(Error::new(format!(
                "Invalid relationship format: {text}. Please use the format \
                 `many_to_many:name:through:destination`."
            )));
        }
        if !is_valid_name(name) {
            return Err(Error::new(format!("Invalid relationship name provided: {name}")));
        }
        let mut options = vec![];
        for modifier in modifiers {
            options.push(match modifier.as_str() {
                "public" => "public? true",
                "sensitive" | "sensitive?" => "sensitive? true",
                "primary_key" if type_ == "belongs_to" => "primary_key? true",
                "required" if type_ == "belongs_to" => "allow_nil? false",
                modifier if type_ == "many_to_many" => {
                    return Err(Error::new(format!(
                        "Invalid modifier `{modifier}` for many_to_many relationship, valid \
                         modifiers are `public` and `sensitive`"
                    )));
                }
                modifier @ ("primary_key" | "required") => {
                    return Err(Error::new(format!(
                        "The {modifier} modifier is only valid for belongs_to relationships, saw \
                         it in `{type_}:{name}`"
                    )));
                }
                modifier => {
                    return Err(Error::new(format!(
                        "Invalid modifier `{modifier}` for `{type_}:{name}`, valid modifiers are \
                         `public` and `sensitive`, and for belongs_to `primary_key` and `required`"
                    )));
                }
            });
        }
        let (type_, name) = (type_.clone(), name.clone());
        Ok(Relationship { type_, name, through, destination: destination.clone(), options })
    }
}

fn default_actions(types: &[String], attributes: &[Attribute]) -> Result<Option<String>> {
    if types.is_empty() {
        return Ok(None);
    }
    let public = attributes.iter().filter(|attribute| attribute.is_public);
    let accept: Vec<String> = public.map(|attribute| format!(":{}", attribute.name)).collect();
    let (mut names, mut keys) = (vec![], vec![]);
    for type_ in types {
        match type_.as_str() {
            "read" | "destroy" => names.push(format!(":{type_}")),
            "create" | "update" => keys.push(format!("{type_}: [{}]", accept.join(", "))),
            _ => {
                return Err(Error::new(format!(
                    "Invalid default action type given to `--default-actions`: {type_:?}."
                )));
            }
        }
    }
    names.extend(keys);
    Ok(Some(format!("defaults [{}]", names.join(", "))))
}

/// Sets an option in the header of a resource to an item.
fn set_header(project: &mut Project, name: &Name, option: &str, item: &Item) -> Result<()> {
    let definition = project.definition(name, &[Kind::Resource])?;
    let module = definition.map(|definition| definition.module).unwrap_or_default();
    let code = project.refer(&module, item)?;
    project.edit(name, &[Kind::Resource], |text, resource| resource.set_option(text, option, &code))
}

// Base resources

fn base_resource_name(project: &Project, base: &str) -> Result<Name> {
    let name = Name::parse(base, &project.crate_name)?;
    if project.definition(&name, &[Kind::ResourceFragment])?.is_none() {
        return Err(Error::new(format!(
            "The base resource `{name}` does not exist.\n\n\
             You can generate it with `cargo ash gen base-resource {name}`."
        )));
    }
    Ok(name)
}
fn add_fragment(project: &mut Project, resource: &Name, fragment: &Name) -> Result<()> {
    let Some(definition) = project.definition(resource, &[Kind::Resource])? else { return Ok(()) };
    let item = project.local_item(fragment)?;
    let code = project.refer(&definition.module, &item)?;
    project.edit(resource, &[Kind::Resource], |text, resource| {
        resource.add_to_option(text, "fragments", &code)
    })
}
/// Creates a fragment for what all resources have in common, and adds it to all of them.
pub fn base_resource(project: &mut Project, name: &str) -> Result<()> {
    let name = Name::parse(name, &project.crate_name)?;
    assert_new(project, &name)?;
    let resources = resource::list_resources(project)?;
    let code = format!(
        "resource_fragment! {{\n    \
         /// What all resources have in common. They use it with `fragments: [{0}]`.\n    \
         pub {0};\n}}",
        name.name
    );
    project.add_exported_item(&name, &["ash::resource_fragment"], &code)?;
    for resource in resources {
        add_fragment(project, &resource, &name)?;
    }
    Ok(())
}

// Types

/// Creates an enum. With a short name, it can be used like a built in type.
pub fn enumeration(
    project: &mut Project,
    name: &str,
    values: &[String],
    short_name: Option<&str>,
    ignore_if_exists: bool,
) -> Result<()> {
    let name = Name::parse(name, &project.crate_name)?;
    if exists(project, &name)? && ignore_if_exists {
        return Ok(());
    }
    assert_new(project, &name)?;
    let values: Vec<String> = values
        .iter()
        .map(|value| if is_valid_name(value) { format!(":{value}") } else { format!(":{value:?}") })
        .collect();
    let mut body = format!("pub {} {{ {} }}", name.name, values.join(", "));
    if body.len() > 90 {
        body = format!("pub {} {{\n        {},\n    }}", name.name, values.join(",\n        "));
    }
    project.add_exported_item(&name, &[PRELUDE], &format!("enum_type! {{\n    {body}\n}}"))?;
    match short_name {
        Some(short_name) => config::add_custom_type(project, short_name, &name),
        None => Ok(()),
    }
}

// Implementations of traits

fn implementation(
    project: &mut Project,
    name: &str,
    trait_: &str,
    imports: &[&str],
    usage: &str,
    body: &str,
) -> Result<Name> {
    let name = Name::parse(name, &project.crate_name)?;
    assert_new(project, &name)?;
    // These have optional methods that Ash has to know about
    let attribute = if matches!(trait_, "Change" | "Validation") { "#[callbacks]\n" } else { "" };
    let code = format!(
        "{}#[derive(Clone, Debug)]\npub struct {1};\n\n{attribute}impl {trait_} for {1} {{\n{2}\n}}",
        usage.replace("{name}", &name.name),
        name.name,
        crate::text::indented(body, "    ")
    );
    project.add_exported_item(&name, imports, &code)?;
    Ok(name)
}
pub fn change(project: &mut Project, name: &str) -> Result<()> {
    implementation(
        project,
        name,
        "Change",
        &[PRELUDE, "ash::resource::change::Change"],
        "/// Use it with `change {name}`. Options are fields: `change {{name}, limit: 10}`.\n",
        "fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {\n    \
         changeset\n}",
    )
    .map(drop)
}
pub fn preparation(project: &mut Project, name: &str) -> Result<()> {
    implementation(
        project,
        name,
        "Preparation",
        &[PRELUDE, "ash::resource::preparation::Preparation"],
        "/// Use it with `prepare {name}`. Options are fields: `prepare {{name}, limit: 10}`.\n",
        "fn prepare(&self, query: Query, _context: &Context) -> Query {\n    query\n}",
    )
    .map(drop)
}
pub fn validation(project: &mut Project, name: &str) -> Result<()> {
    implementation(
        project,
        name,
        "Validation",
        &[PRELUDE, "ash::resource::validation::Validation"],
        "/// Use it with `validate {name}`. Options are fields: `validate {{name}, limit: 10}`.\n",
        "fn validate(&self, _subject: SubjectRef<'_>, _context: &Context) -> Result<()> {\n    \
         Ok(())\n}",
    )
    .map(drop)
}
/// Creates a custom expression, and adds it to the settings.
pub fn custom_expression(
    project: &mut Project,
    path: &str,
    name: Option<&str>,
    arguments: &[String],
) -> Result<()> {
    let parsed = Name::parse(path, &project.crate_name)?;
    let called = name.map_or_else(|| snake_case(&parsed.name), str::to_owned);
    if !is_valid_name(&called) {
        return Err(Error::new(format!("Invalid name of an expression: {called}")));
    }
    let types: Vec<String> =
        arguments.iter().map(|type_| format!("({type_:?}.into(), Keyword::new())")).collect();
    let mut arguments = format!("    vec![vec![{}]]", types.join(", "));
    // Like rustfmt
    if arguments.len() > 60 {
        let types: Vec<String> = types.iter().map(|type_| format!("        {type_},")).collect();
        arguments = format!("    vec![vec![\n{}\n    ]]", types.join("\n"));
    }
    let body = format!(
        "fn name(&self) -> Atom {{\n    \
             atom!({called:?})\n\
         }}\n\
         /// The types of the arguments, one list for each way to call it.\n\
         fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {{\n\
             {arguments}\n\
         }}\n\
         /// What to use for a data layer, or `None` if there is nothing for it.\n\
         fn expression(&self, _data_layer: Atom, arguments: &[Expr]) -> Option<Expr> {{\n    \
             arguments.first().cloned()\n\
         }}"
    );
    let usage = format!("/// Use it as `{called}(..)` in expressions.\n");
    let imports = [PRELUDE, "ash::expr::CustomExpression"];
    let name = implementation(project, path, "CustomExpression", &imports, &usage, &body)?;
    config::add_custom_expression(project, &name)
}
