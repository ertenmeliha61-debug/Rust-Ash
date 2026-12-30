//! The preparations that come with Ash. Definitions use them by name:
//! `prepare build(sort: [title: :asc])`.

use super::super::change::builtins::context_map;
use super::super::validation::SubjectKind;
use super::Preparation;
use crate::changeset::{AfterAction, BeforeAction};
use crate::load::LoadStatement;
use crate::{
    ActionInput, Atom, Context, Expr, FromValue, Keyword, Map, Query, Record, Result, Value, atom,
};
use std::any::Any;
use std::sync::Arc;

/// Changes the query with options: `filter`, `sort`, `load`, `limit`, `select` and everything else
/// that [`Query::build`] knows.
///
/// In generic actions the options are `arguments`, a map of arguments to set, `context` and `load`.
pub fn build(options: Keyword) -> Arc<dyn Preparation> {
    Arc::new(Build { options })
}
/// Merges a map into the context. It can contain templates.
pub fn set_context(context: impl Into<Expr>) -> Arc<dyn Preparation> {
    Arc::new(SetContext { context: context.into() })
}
/// [`set_context`] with a function that computes the context.
pub fn set_context_with(
    f: impl Fn(&Query) -> Result<Map> + Send + Sync + 'static,
) -> Arc<dyn Preparation> {
    Arc::new(SetQueryContextWith(f))
}
/// [`set_context_with`] for generic actions.
pub fn set_input_context_with(
    f: impl Fn(&ActionInput) -> Result<Map> + Send + Sync + 'static,
) -> Arc<dyn Preparation> {
    Arc::new(SetInputContextWith(f))
}
/// Adds a hook that runs right before the data layer is called. See [`Query::before_action`].
pub fn before_action<R: Into<BeforeAction<Query>>>(
    callback: impl Fn(Query, &Context) -> R + Send + Sync + 'static,
) -> Arc<dyn Preparation> {
    let callback = Arc::new(callback);
    Arc::new(QueryHook {
        name: atom!("Ash.Resource.Preparation.BeforeAction"),
        add: Box::new(move |query, context| {
            let (callback, context) = (callback.clone(), context.clone());
            query.before_action(move |query| callback(query, &context))
        }),
    })
}
/// Adds a hook that runs on the records that were read. See [`Query::after_action`].
pub fn after_action<R: Into<AfterAction<Vec<Record>>>>(
    callback: impl Fn(&Query, Vec<Record>, &Context) -> Result<R> + Send + Sync + 'static,
) -> Arc<dyn Preparation> {
    let callback = Arc::new(callback);
    Arc::new(QueryHook {
        name: atom!("Ash.Resource.Preparation.AfterAction"),
        add: Box::new(move |query, context| {
            let (callback, context) = (callback.clone(), context.clone());
            query.after_action(move |query, records| callback(query, records, &context))
        }),
    })
}
/// [`before_action`] for generic actions.
pub fn before_generic_action<R: Into<BeforeAction<ActionInput>>>(
    callback: impl Fn(ActionInput, &Context) -> R + Send + Sync + 'static,
) -> Arc<dyn Preparation> {
    let callback = Arc::new(callback);
    Arc::new(InputHook {
        name: atom!("Ash.Resource.Preparation.BeforeAction"),
        add: Box::new(move |input, context| {
            let (callback, context) = (callback.clone(), context.clone());
            input.before_action(move |input| callback(input, &context))
        }),
    })
}
/// [`after_action`] for generic actions. The hook gets the result of the action.
pub fn after_generic_action<R: Into<AfterAction<Value>>>(
    callback: impl Fn(&ActionInput, Value, &Context) -> Result<R> + Send + Sync + 'static,
) -> Arc<dyn Preparation> {
    let callback = Arc::new(callback);
    Arc::new(InputHook {
        name: atom!("Ash.Resource.Preparation.AfterAction"),
        add: Box::new(move |input, context| {
            let (callback, context) = (callback.clone(), context.clone());
            input.after_action(move |input, result| callback(input, result, &context))
        }),
    })
}

/// The options of [`build`] in generic actions.
const INPUT_OPTIONS: [&str; 3] = ["arguments", "context", "load"];
/// See [`build`].
pub struct Build {
    pub options: Keyword,
}
impl Preparation for Build {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Preparation.Build")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("options", self.options.clone())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn supports(&self) -> Vec<SubjectKind> {
        let mut supported = vec![];
        if !self.options.has_key("arguments") {
            supported.push(SubjectKind::Query);
        }
        if self.options.keys().all(|name| INPUT_OPTIONS.contains(&name.as_str())) {
            supported.push(SubjectKind::ActionInput);
        }
        supported
    }
    fn prepare(&self, query: Query, _context: &Context) -> Query {
        match crate::SubjectRef::Query(&query).fill_options(&self.options) {
            Ok(options) => Query::build(query, &options),
            Err(error) => query.add_error(error),
        }
    }
    fn prepare_input(&self, input: ActionInput, _context: &Context) -> ActionInput {
        let options = match crate::SubjectRef::ActionInput(&input).fill_options(&self.options) {
            Ok(options) => options,
            Err(error) => return input.add_error(error),
        };
        let build = |input: ActionInput, (name, value): &(Atom, Value)| -> Result<ActionInput> {
            Ok(match name.as_str() {
                "arguments" => input.set_arguments(Map::from_value(value.clone())?),
                "context" => input.set_context(Map::from_value(value.clone())?),
                _ => input.load(LoadStatement::from_value(value)?),
            })
        };
        options.iter().fold(input, |input, option| {
            build(input.clone(), option).unwrap_or_else(|error| input.add_error(error))
        })
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// See [`set_context`].
pub struct SetContext {
    pub context: Expr,
}
impl Preparation for SetContext {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Preparation.SetContext")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("context", self.context.clone())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Query, SubjectKind::ActionInput]
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn prepare(&self, query: Query, _context: &Context) -> Query {
        match context_map(&self.context, (&query).into()) {
            Ok(context) => query.set_context(context),
            Err(error) => query.add_error(error),
        }
    }
    fn prepare_input(&self, input: ActionInput, _context: &Context) -> ActionInput {
        match context_map(&self.context, (&input).into()) {
            Ok(context) => input.set_context(context),
            Err(error) => input.add_error(error),
        }
    }
}

struct SetQueryContextWith<F>(F);
impl<F> Preparation for SetQueryContextWith<F>
where
    F: Fn(&Query) -> Result<Map> + Send + Sync + 'static,
{
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Preparation.SetContext")
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn prepare(&self, query: Query, _context: &Context) -> Query {
        match (self.0)(&query) {
            Ok(context) => query.set_context(context),
            Err(error) => query.add_error(error),
        }
    }
}
struct SetInputContextWith<F>(F);
impl<F> Preparation for SetInputContextWith<F>
where
    F: Fn(&ActionInput) -> Result<Map> + Send + Sync + 'static,
{
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Preparation.SetContext")
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::ActionInput]
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn prepare_input(&self, input: ActionInput, _context: &Context) -> ActionInput {
        match (self.0)(&input) {
            Ok(context) => input.set_context(context),
            Err(error) => input.add_error(error),
        }
    }
}

type AddHook<T> = Box<dyn Fn(T, &Context) -> T + Send + Sync>;

/// Adds a hook to a query.
struct QueryHook {
    name: Atom,
    add: AddHook<Query>,
}
impl Preparation for QueryHook {
    fn name(&self) -> Atom {
        self.name
    }
    fn prepare(&self, query: Query, context: &Context) -> Query {
        (self.add)(query, context)
    }
}
/// Adds a hook to the input of a generic action.
struct InputHook {
    name: Atom,
    add: AddHook<ActionInput>,
}
impl Preparation for InputHook {
    fn name(&self) -> Atom {
        self.name
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::ActionInput]
    }
    fn prepare_input(&self, input: ActionInput, context: &Context) -> ActionInput {
        (self.add)(input, context)
    }
}
