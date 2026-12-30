//! Streaming of queries, one batch at a time.

use super::{ReadOptions, ReadOutcome, requests, run as run_read};
use crate::actions::helpers::set_context_and_get_opts;
use crate::data_layer::{self, Feature};
use crate::opts::StreamStrategy;
use crate::page::PageOpts;
use crate::resource::{Action, ActionType};
use crate::{AshError, Atom, Domain, ErrorKind, Map, Opts, Query, Record, Result, Value, atom};
use std::sync::Arc;

/// The records of a stream. Ends after the first error.
pub type RecordStream = Box<dyn Iterator<Item = Result<Record>> + Send>;

const DEFAULT_BATCH_SIZE: usize = 250;

/// Reads a query in batches, on demand.
pub fn run(domain: Option<Domain>, query: Query, opts: Opts) -> Result<RecordStream> {
    let (query, mut opts) = set_context_and_get_opts(domain, query, opts)?;
    let mut query = if query.action.is_some() {
        query
    } else {
        let action = match opts.action {
            Some(action) => action,
            None => query.resource.require_primary_action(ActionType::Read)?.name,
        };
        query.for_read(action, Map::new(), opts.clone())
    };
    let strategy = stream_strategy(&query, opts.stream_with.take(), opts.allow_stream_with.take())?;
    if let Some(action) = &query.action {
        requests::check_pagination(action, &query, &Opts::default())?;
    }
    if let Some(error) = query.to_error() {
        return Err(error);
    }
    let given = opts.batch_size.take();
    let batch_size = match strategy {
        StreamStrategy::FullRead => DEFAULT_BATCH_SIZE,
        _ => batch_size(&query, given)?,
    };
    opts.stream = None;
    opts.page = None;
    let limit = query.limit;
    let offset_pages = query
        .action
        .as_ref()
        .and_then(|action| action.pagination.as_ref())
        .is_some_and(|pagination| pagination.offset);
    let progress = match strategy {
        StreamStrategy::FullRead => {
            // Everything is read at once, which is an error when the action requires pagination.
            query.page = None;
            let has_default = |action: &Arc<Action>| {
                action.pagination.as_ref().is_some_and(|p| p.default_limit.is_some())
            };
            if query.action.as_ref().is_some_and(has_default) {
                opts.page = Some(PageOpts::disabled());
            }
            Progress::Everything
        }
        StreamStrategy::Keyset => {
            query.private.read.streaming_by_keyset = true;
            Progress::Keyset(None)
        }
        StreamStrategy::Offset if offset_pages => Progress::OffsetPage(0),
        StreamStrategy::Offset => Progress::Offset(query.offset),
    };
    if strategy != StreamStrategy::FullRead {
        query.private.read.bypass_max_page_size = true;
    }
    let batches = Batches { query, opts, batch_size, progress };
    let records = batches.flat_map(|batch| match batch {
        Ok(records) => records.into_iter().map(Ok).collect::<Vec<_>>(),
        Err(error) => vec![Err(error)],
    });
    Ok(match limit.filter(|_| strategy != StreamStrategy::FullRead) {
        Some(limit) => Box::new(records.take(limit)),
        None => Box::new(records),
    })
}

/// Where a stream continues.
enum Progress {
    Keyset(Option<Seek>),
    /// With the offset pagination of the action.
    OffsetPage(usize),
    /// With a limit and offset of the query itself.
    Offset(usize),
    Everything,
    Done,
}
/// The last record that was read.
#[derive(Clone)]
enum Seek {
    Position(Vec<Value>),
    /// For data layers that implement keysets.
    Keyset(String),
}
impl Seek {
    /// Where to go on after a batch.
    fn after(query: Query, records: &[Record]) -> Result<Self> {
        if let Some(position) = query.private.read.last_position {
            return Ok(Seek::Position(position));
        }
        let keyset = records.last().and_then(|record| record.get_metadata(atom!("keyset")));
        match keyset.and_then(Value::as_str) {
            Some(keyset) => Ok(Seek::Keyset(keyset.to_owned())),
            None => Err(AshError::framework(format!(
                "Can not continue the stream of {:?}, because its last batch has no keyset",
                query.resource
            ))),
        }
    }
}
struct Batches {
    query: Query,
    opts: Opts,
    batch_size: usize,
    progress: Progress,
}
impl Iterator for Batches {
    type Item = Result<Vec<Record>>;
    fn next(&mut self) -> Option<Self::Item> {
        let progress = std::mem::replace(&mut self.progress, Progress::Done);
        let limit = self.batch_size;
        let mut query = self.query.clone();
        let mut opts = self.opts.clone();
        match &progress {
            Progress::Done => return None,
            Progress::Everything => {}
            Progress::Keyset(after) => {
                let page = PageOpts::new().limit(limit);
                opts.page = Some(match after {
                    Some(Seek::Keyset(keyset)) => page.after(keyset.clone()),
                    Some(Seek::Position(position)) => {
                        query.private.read.stream_position = Some(position.clone());
                        page
                    }
                    None => page,
                });
            }
            Progress::OffsetPage(offset) => {
                opts.page = Some(PageOpts::new().limit(limit).offset(*offset));
            }
            Progress::Offset(offset) => {
                query.limit = Some(limit);
                query.offset = *offset;
            }
        }
        // Whether to continue is known from the page.
        let options = ReadOptions { opts, ..Default::default() };
        let (records, more, ran) = match run_read(query, None, options) {
            Ok((ReadOutcome::Page(page), ran)) => (page.results, page.more, ran),
            Ok((outcome, ran)) => {
                let records = outcome.into_records();
                let more = matches!(progress, Progress::Offset(_)) && records.len() >= limit;
                (records, more, ran)
            }
            Err(error) => return Some(Err(error)),
        };
        if more {
            self.progress = match progress {
                Progress::Keyset(_) => match Seek::after(ran, &records) {
                    Ok(last) => Progress::Keyset(Some(last)),
                    Err(error) => return Some(Err(error)),
                },
                Progress::OffsetPage(offset) => Progress::OffsetPage(offset + limit),
                Progress::Offset(offset) => Progress::Offset(offset + limit),
                other => other,
            };
        }
        Some(Ok(records))
    }
}

fn batch_size(query: &Query, given: Option<usize>) -> Result<usize> {
    let pagination = query.action.as_ref().and_then(|action| action.pagination.as_ref());
    let max = pagination.and_then(|pagination| pagination.max_page_size);
    let size = given
        .or_else(|| pagination.and_then(|pagination| pagination.default_limit))
        .or(max)
        .unwrap_or(DEFAULT_BATCH_SIZE);
    if size == 0 {
        return Err(AshError::framework(format!(
            "Invalid `:batch_size` {size} for streaming {:?}. `:batch_size` must be a positive \
             integer.",
            query.resource
        )));
    }
    Ok(max.map_or(size, |max| size.min(max)))
}

/// Chooses how to stream a query that was built for an action: `chosen` when it is possible, or the
/// best strategy that is not worse than `allowed`. Fails with `NonStreamableAction`.
pub fn stream_strategy(
    query: &Query,
    chosen: Option<StreamStrategy>,
    allowed: Option<StreamStrategy>,
) -> Result<StreamStrategy> {
    let action = query.action.as_ref();
    let pagination = action.and_then(|action| action.pagination.as_ref());
    let by_keyset = pagination.is_some_and(|pagination| pagination.keyset);
    let by_offset_pages = pagination.is_some_and(|pagination| pagination.offset);
    let by_offset = !requires_keyset_pagination(query)
        && (by_offset_pages
            || (data_layer::can(query.resource, Feature::Limit)
                && data_layer::can(query.resource, Feature::Offset)));
    let not_streamable = |types: &[&str]| {
        let types: Vec<Atom> = types.iter().map(|name| Atom::new(name)).collect();
        Err(AshError::new(ErrorKind::NonStreamableAction)
            .resource(query.resource)
            .with("action", action.map(|action| action.name))
            .with("types", types))
    };
    match (chosen, allowed.unwrap_or(StreamStrategy::Keyset)) {
        (Some(StreamStrategy::Keyset), _) if !by_keyset => not_streamable(&["keyset"]),
        (Some(StreamStrategy::Offset), _) if !by_offset => not_streamable(&["offset"]),
        (Some(chosen), _) => Ok(chosen),
        (None, _) if by_keyset => Ok(StreamStrategy::Keyset),
        (None, StreamStrategy::Offset | StreamStrategy::FullRead) if by_offset => {
            Ok(StreamStrategy::Offset)
        }
        (None, StreamStrategy::FullRead) => Ok(StreamStrategy::FullRead),
        (None, StreamStrategy::Offset) => not_streamable(&["keyset", "offset"]),
        (None, StreamStrategy::Keyset) => not_streamable(&["keyset"]),
    }
}
/// Whether the action can only be read with keyset pagination.
pub fn requires_keyset_pagination(query: &Query) -> bool {
    let pagination = query.action.as_ref().and_then(|action| action.pagination.as_ref());
    pagination.is_some_and(|p| p.keyset && !p.offset && p.required)
}
