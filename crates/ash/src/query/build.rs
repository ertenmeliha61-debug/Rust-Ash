//! Building a query from options, as `prepare build(..)` does.

use super::*;
use crate::filter::FilterInput;
use crate::resource::calculation::{Calculation, IntoCalculation};
use crate::resource::{AggregateKind, MultitenancyMode};
use crate::sort::SortInput;
use crate::{ErrorKind, Expr, Keyword, TypeRef};

impl Query {
    /// Applies options to a query, in the order they are given (`Ash.Query.build/2`):
    /// `filter`, `filter_input`, `sort`, `sort_input`, `default_sort`, `distinct`,
    /// `distinct_sort`, `limit`, `offset`, `load`, `strict_load`, `select`, `ensure_selected`,
    /// `deselect`, `aggregate`, `calculate`, `lock`, `page` and `context`.
    ///
    /// ```
    /// use ash::prelude::*;
    /// # resource! {
    /// #     pub Post, domain: Blog, data_layer: Ets;
    /// #     attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    /// #     actions { defaults [:read, :destroy, create: :*, update: :*] }
    /// # }
    /// # domain! {
    /// #     pub Blog;
    /// #     resources { resource Post { define :list_posts, action: :read } }
    /// # }
    ///
    /// # fn main() -> ash::Result<()> {
    /// # ash::create_input(Post, map! { title: "fred" }, ())?;
    /// let options = kw! { filter: map! { title: "fred" }, sort: "-title", limit: 1 };
    /// let query = Query::build(Post, &options);
    /// assert_eq!(ash::read(query, ())?.len(), 1);
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(query: impl Into<Query>, options: &Keyword) -> Query {
        options.iter().fold(query.into(), |query, (name, value)| {
            match query.clone().build_option(*name, value) {
                Ok(query) => query,
                Err(error) => query.add_error_at(error, &[Value::Atom(*name)]),
            }
        })
    }
    fn build_option(self, name: Atom, value: &Value) -> Result<Query> {
        let atoms = |value: &Value| -> Result<Vec<Atom>> {
            let name = |value: &Value| {
                value.as_text().map(Atom::new).ok_or_else(|| invalid_option(name, value))
            };
            match value {
                Value::Nil => Ok(vec![]),
                Value::List(items) => items.iter().map(name).collect(),
                value => Ok(vec![name(value)?]),
            }
        };
        let count = |value: &Value, kind: ErrorKind| -> Result<Option<usize>> {
            match value {
                Value::Nil => Ok(None),
                Value::Int(count) => Ok(Some(usize::try_from(*count).unwrap_or(0))),
                value => Err(AshError::new(kind).with(name, value.clone())),
            }
        };
        Ok(match name.as_str() {
            "filter" => self.filter(FilterInput::from(value.clone())),
            "filter_input" => self.filter_input(FilterInput::from(value.clone())),
            "sort" => self.sort(SortInput::from_value(value)?),
            "sort_input" => {
                let texts: Option<Vec<&str>> = match value {
                    Value::List(items) => items.iter().map(Value::as_text).collect(),
                    value => value.as_text().map(|text| vec![text]),
                };
                match texts {
                    Some(texts) => self.sort_input(texts.join(",")),
                    None => self.sort_input(SortInput::from_value(value)?),
                }
            }
            "default_sort" => self.default_sort(SortInput::from_value(value)?),
            "distinct" => self.distinct(SortInput::from_value(value)?),
            "distinct_sort" => self.distinct_sort(SortInput::from_value(value)?),
            "limit" => self.limit(count(value, ErrorKind::InvalidLimit)?),
            "offset" => self.offset(count(value, ErrorKind::InvalidOffset)?),
            "load" => self.load(LoadStatement::from_value(value)?),
            "strict_load" => self.load_with(LoadStatement::from_value(value)?, true),
            "select" => self.select_fields(&atoms(value)?),
            "deselect" => self.deselect_fields(&atoms(value)?),
            "ensure_selected" => self.ensure_selected_fields(&atoms(value)?),
            "aggregate" => self.build_aggregate(value)?,
            "calculate" => self.build_calculation(value)?,
            "lock" => match value.as_text() {
                Some(lock) => self.lock(lock),
                None if value.is_nil() => self.unset(&[QueryPart::Lock]),
                None => return Err(invalid_option(name, value)),
            },
            "page" => self.page(PageOpts::from_value(value)?),
            "context" => match value {
                Value::Map(context) => self.set_context((**context).clone()),
                Value::Nil => self,
                value => return Err(invalid_option(name, value)),
            },
            _ => {
                return Err(AshError::framework(format!(
                    "unknown options [{name:?}], valid options are: [:filter, :filter_input, \
                     :sort, :sort_input, :default_sort, :distinct_sort, :limit, :offset, :load, \
                     :strict_load, :select, :ensure_selected, :aggregate, :calculate, :distinct, \
                     :context]"
                )));
            }
        })
    }
    /// `{name, kind, relationship}` or `{name, kind, relationship, options}`
    fn build_aggregate(self, value: &Value) -> Result<Query> {
        let invalid = || invalid_option(Atom::new("aggregate"), value);
        let (name, kind, relationship, options) = match value.as_tuple().ok_or_else(invalid)? {
            [name, kind, relationship] => (name, kind, relationship, None),
            [name, kind, relationship, options] => (name, kind, relationship, Some(options)),
            _ => return Err(invalid()),
        };
        let kind = kind.as_text().and_then(AggregateKind::parse).ok_or_else(invalid)?;
        let path: Vec<&str> = match relationship {
            Value::List(names) => {
                names.iter().map(Value::as_text).collect::<Option<_>>().ok_or_else(invalid)?
            }
            name => vec![name.as_text().ok_or_else(invalid)?],
        };
        let options = match options {
            Some(Value::Keyword(options)) => AggregateOpts::from_keyword(options)?,
            None | Some(Value::Nil) => AggregateOpts::default(),
            Some(_) => return Err(invalid()),
        };
        Ok(self.aggregate(name.clone(), kind, &path, options))
    }
    /// `{name, type, expression or calculation}`, with arguments as an optional fourth part
    fn build_calculation(self, value: &Value) -> Result<Query> {
        let invalid = || invalid_option(Atom::new("calculate"), value);
        let (name, type_, calculation, arguments) = match value.as_tuple().ok_or_else(invalid)? {
            [name, type_, calculation] => (name, type_, calculation, Map::new()),
            [name, type_, calculation, Value::Map(arguments)] => {
                (name, type_, calculation, (**arguments).clone())
            }
            _ => return Err(invalid()),
        };
        let type_ = type_from_value(type_).ok_or_else(invalid)?;
        let module = match calculation {
            Value::Opaque(opaque) => match opaque.downcast_ref::<Arc<dyn Calculation>>() {
                Some(module) => module.clone(),
                None => return Err(invalid()),
            },
            value => Expr::value(value.clone()).into_calculation(),
        };
        Ok(self.calculate(name.clone(), type_, module, arguments))
    }
}

fn invalid_option(name: Atom, value: &Value) -> AshError {
    AshError::framework(format!("invalid value for {name:?} option: {value:?}"))
}
fn type_from_value(value: &Value) -> Option<TypeRef> {
    match value {
        Value::Type(type_) => Some(type_.clone()),
        Value::Tuple(parts) => match parts.as_slice() {
            [Value::Atom(array), inner] if *array == "array" => {
                Some(TypeRef::array(type_from_value(inner)?))
            }
            _ => None,
        },
        value => crate::types::get_type(value.as_text()?),
    }
}

impl AggregateKind {
    /// The kind with the given name. Custom aggregates need a type, so they have no name.
    pub fn parse(name: &str) -> Option<AggregateKind> {
        use AggregateKind::*;
        [Count, First, Sum, List, Avg, Max, Min, Exists]
            .into_iter()
            .find(|kind| kind.as_str() == name)
    }
}
impl AggregateOpts {
    /// Reads options that consist of plain values, such as those of an inline aggregate in an
    /// expression: `count(comments, query: [filter: expr(likes > 10)])`.
    pub fn from_keyword(options: &Keyword) -> Result<AggregateOpts> {
        let mut opts = AggregateOpts::default();
        for (name, value) in options {
            let invalid = || invalid_option(*name, value);
            let boolean = || value.as_bool().ok_or_else(invalid);
            let atom = || value.as_text().map(Atom::new).ok_or_else(invalid);
            if value.is_nil() {
                continue;
            }
            match name.as_str() {
                "query" => match value {
                    Value::Keyword(query) => opts.read_query_options(query)?,
                    Value::Opaque(query) => {
                        let query = query.downcast_ref::<Query>().ok_or_else(invalid)?;
                        opts.query = Some(Box::new(query.clone()));
                    }
                    _ => return Err(invalid()),
                },
                "filter" => opts.filter = Some(Expr::value(value.clone())),
                "sort" => opts.sort = Some(SortInput::from_value(value)?),
                "field" => opts.field = Some(RefField::Name(atom()?)),
                "expr" => opts.expr = Some(Expr::value(value.clone())),
                "expr_type" => {
                    opts.expr_type = Some(match value {
                        Value::Tuple(parts)
                            if parts.len() == 2 && parts[1].as_keyword().is_some() =>
                        {
                            let constraints = parts[1].as_keyword().cloned().unwrap_or_default();
                            (type_from_value(&parts[0]).ok_or_else(invalid)?, constraints)
                        }
                        value => (type_from_value(value).ok_or_else(invalid)?, Keyword::new()),
                    });
                }
                "arguments" => {
                    opts.arguments = value.as_map().cloned().ok_or_else(invalid)?;
                }
                "default" => opts.default = Some(value.clone()),
                "filterable?" => opts.filterable = Some(boolean()?),
                "sortable?" => opts.sortable = Some(boolean()?),
                "type" => opts.type_ = Some(type_from_value(value).ok_or_else(invalid)?),
                "constraints" => {
                    opts.constraints = value.as_keyword().cloned().ok_or_else(invalid)?;
                }
                "uniq?" => opts.uniq = boolean()?,
                "include_nil?" => opts.include_nil = boolean()?,
                "join_filters" => {
                    for (path, filter) in value.as_map().ok_or_else(invalid)? {
                        let path: Option<Vec<Atom>> = match path {
                            Value::List(path) => {
                                path.iter().map(|name| name.as_text().map(Atom::new)).collect()
                            }
                            name => name.as_text().map(|name| vec![Atom::new(name)]),
                        };
                        let path = path.ok_or_else(invalid)?;
                        opts.join_filters.push((path, Expr::value(filter.clone())));
                    }
                }
                "sensitive?" => opts.sensitive = boolean()?,
                "authorize?" => opts.authorize = Some(boolean()?),
                "read_action" => opts.read_action = Some(atom()?),
                "tenant" => opts.tenant = Some(value.clone()),
                "multitenancy" => {
                    opts.multitenancy =
                        Some(MultitenancyMode::parse(&atom()?).ok_or_else(invalid)?);
                }
                _ => return Err(AshError::framework(format!("unknown options [{name:?}]"))),
            }
        }
        Ok(opts)
    }
    fn read_query_options(&mut self, options: &Keyword) -> Result<()> {
        for (name, value) in options {
            match name.as_str() {
                "filter" => self.filter = Some(Expr::value(value.clone())),
                "sort" => self.sort = Some(SortInput::from_value(value)?),
                "field" => {
                    let field = value.as_text().ok_or_else(|| invalid_option(*name, value))?;
                    self.field = Some(RefField::Name(Atom::new(field)));
                }
                _ => return Err(AshError::framework(format!("unknown options [{name:?}]"))),
            }
        }
        Ok(())
    }
}
