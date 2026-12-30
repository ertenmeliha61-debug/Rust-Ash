//! One subscription over server-sent events.

use crate::protocol::{key, resource, wrong};
use crate::{Realtime, closed, refuse};
use ash::http::{RequestExt, RequestScope};
use ash_api::{Api, ClientError, Event, List, Selection, Watch, Watching};
use axum::extract::{Path, Query, State};
use axum::http::Extensions;
use axum::response::sse::{Event as Sent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream::unfold;
use serde_json::Value as Json;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::pin::Pin;
use tokio::sync::watch;
use tokio::time::{Sleep, sleep};

pub(crate) async fn stream(
    State(realtime): State<Realtime>,
    Path(name): Path<String>,
    Query(params): Query<Vec<(String, String)>>,
    extensions: Extensions,
) -> Response {
    let closing = realtime.closing.subscribe();
    let begun = match wanted(&realtime.api, extensions.scope(), &name, params) {
        Ok(watch) => realtime.begin(watch).await,
        Err(error) => Err(error),
    };
    let (watching, events) = match begun {
        Ok(begun) => begun,
        Err(error) => return refuse(&error),
    };
    let options = realtime.options.clone();
    let stream = Stream {
        watching,
        events: events.into(),
        end: Box::pin(sleep(options.max_age)),
        closing,
        has_failed: false,
        _realtime: realtime,
    };
    let keep_alive = KeepAlive::new().interval(options.keep_alive);
    let events = Sse::new(unfold(stream, Stream::next)).keep_alive(keep_alive);
    // Otherwise nginx collects the events until it has enough of them.
    ([("x-accel-buffering", "no")], events).into_response()
}
/// Reads the query of the URL. The application can have parameters of its own there, so unknown ones are
/// no mistake.
fn wanted(
    api: &Api,
    scope: RequestScope,
    name: &str,
    params: Vec<(String, String)>,
) -> Result<Watch, ClientError> {
    let exposed = resource(api, name)?;
    let mut watch = Watch::new(exposed.resource);
    watch.scope = scope;
    let (mut fields, mut snapshot, mut sort, mut limit) = (None, None, None, None);
    for (name, value) in params {
        let is_new = match name.as_str() {
            "known" => {
                watch.known.push(key(exposed, value.into())?);
                true
            }
            "filter" => {
                let filter: Result<Json, _> = serde_json::from_str(&value);
                let filter = filter.map_err(|_| wrong("filter", "has to be JSON"))?;
                watch.filter.replace(filter).is_none()
            }
            "snapshot" => {
                let is_wanted = value.parse::<bool>();
                let is_wanted =
                    is_wanted.map_err(|_| wrong("snapshot", "has to be true or false"))?;
                snapshot.replace(is_wanted).is_none()
            }
            "limit" => {
                let number = value.parse::<usize>();
                let number = number.map_err(|_| wrong("limit", "has to be a positive number"))?;
                limit.replace(number).is_none()
            }
            "fields" => fields.replace(value).is_none(),
            "sort" => sort.replace(value).is_none(),
            _ => true,
        };
        if !is_new {
            return Err(wrong(&name, "is there more than once"));
        }
    }
    watch.selection = Selection::parse(&fields.unwrap_or_default())?;
    if snapshot == Some(true) {
        watch.snapshot = Some(List { sort, limit, ..Default::default() });
    } else if sort.is_some() || limit.is_some() {
        return Err(wrong("snapshot", "has to be true for a sort or limit"));
    }
    Ok(watch)
}

/// The events of a response. The server only asks for the next one when the client has taken the earlier
/// ones, and drops this when the client is gone, so there is no need for a task and a channel.
struct Stream {
    watching: Watching,
    events: VecDeque<Event>,
    end: Pin<Box<Sleep>>,
    closing: watch::Receiver<bool>,
    has_failed: bool,
    /// Has the other side of `closing`.
    _realtime: Realtime,
}
impl Stream {
    async fn next(mut self) -> Option<(Result<Sent, Infallible>, Self)> {
        while !self.has_failed {
            if let Some(event) = self.events.pop_front() {
                return Some((Ok(sent(event)), self));
            }
            tokio::select! {
                biased;
                () = closed(&mut self.closing) => return None,
                () = &mut self.end => return None,
                next = self.watching.next() => match next {
                    Ok(events) => self.events.extend(events),
                    Err(error) => {
                        self.has_failed = true;
                        // Not `error`, which is what a browser calls it when the connection is lost.
                        let event = Sent::default().event("failed");
                        return Some((Ok(event.data(error.to_json().to_string())), self));
                    }
                },
            }
        }
        None
    }
}
fn sent(event: Event) -> Sent {
    let (name, data) = match event {
        Event::Snapshot { records, more } => {
            ("snapshot", serde_json::json!({"records": records, "more": more}))
        }
        Event::Created(record) => ("created", record),
        Event::Updated(record) => ("updated", record),
        Event::Gone(key) => ("gone", key),
        // A browser ignores events without data.
        Event::Missed => ("missed", serde_json::json!({})),
    };
    Sent::default().event(name).data(data.to_string())
}
