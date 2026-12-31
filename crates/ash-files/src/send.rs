//! From a file in the storage to an answer.

use crate::storage::{Part, storage};
use ash_api::ClientError;
use axum::body::{Body, Bytes};
use axum::http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE,
    ETAG, IF_NONE_MATCH, IF_RANGE, RANGE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::stream::poll_fn;
use std::io::{self, Read};
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;

pub(crate) struct Sent {
    pub key: String,
    pub content_type: String,
    pub disposition: String,
    /// The value of `Cache-Control`.
    pub cache: String,
}

/// What is asked for of a file.
#[derive(Debug, PartialEq)]
enum Wanted {
    All,
    Part(Part),
    /// Something behind the end.
    Nothing,
}
/// Only one range. Anything else can be answered with the whole file.
fn wanted(range: Option<&str>, size: u64) -> Wanted {
    let Some(range) = range.and_then(|range| range.trim().strip_prefix("bytes=")) else {
        return Wanted::All;
    };
    let Some((first, last)) = range.split_once('-') else { return Wanted::All };
    let number = |text: &str| match text.bytes().all(|byte| byte.is_ascii_digit()) {
        true => text.parse::<u64>().ok(),
        false => None,
    };
    let (first, last) = match (number(first), number(last)) {
        (Some(first), Some(last)) if first <= last => (first, last),
        (Some(first), None) if last.is_empty() => (first, u64::MAX),
        (None, Some(0)) if first.is_empty() => return Wanted::Nothing,
        (None, Some(count)) if first.is_empty() => (size.saturating_sub(count), u64::MAX),
        _ => return Wanted::All,
    };
    match first < size {
        true => Wanted::Part(Part { first, last: last.min(size - 1) }),
        false => Wanted::Nothing,
    }
}

/// Blocks. The content is read by another thread, while it is sent.
pub(crate) fn answer(sent: &Sent, headers: &HeaderMap) -> Result<Response, ClientError> {
    // The content of a key never changes, so the key is enough. Its name is random.
    let name = sent.key.rsplit('/').next().unwrap_or_default();
    let tag = format!("\"{}\"", name.split('.').next().unwrap_or_default());
    let text = |name: HeaderName| headers.get(name).and_then(|value| value.to_str().ok());
    let common = [
        (ETAG, tag.clone()),
        (CACHE_CONTROL, sent.cache.clone()),
        (X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
    ];
    let is_known = |tags: &str| {
        tags.split(',').any(|one| one.trim().trim_start_matches("W/") == tag || one.trim() == "*")
    };
    let storage = storage()?;
    let info = storage.info(&sent.key)?.ok_or_else(ClientError::not_found)?;
    if text(IF_NONE_MATCH).is_some_and(is_known) {
        return Ok((StatusCode::NOT_MODIFIED, common).into_response());
    }
    // A part of another version would not fit to what the client has.
    let is_same = text(IF_RANGE).is_none_or(|known| known.trim() == tag);
    let range = text(RANGE).filter(|_| is_same);
    let size = info.size;
    let (status, part) = match wanted(range, size) {
        Wanted::All => (StatusCode::OK, None),
        Wanted::Part(part) => (StatusCode::PARTIAL_CONTENT, Some(part)),
        Wanted::Nothing => {
            let range = [(CONTENT_RANGE, format!("bytes */{size}"))];
            return Ok((StatusCode::RANGE_NOT_SATISFIABLE, common, range).into_response());
        }
    };
    let content = storage.open(&sent.key, part)?.ok_or_else(ClientError::not_found)?;
    let range =
        part.map(|part| [(CONTENT_RANGE, format!("bytes {}-{}/{size}", part.first, part.last))]);
    let about = [
        (CONTENT_TYPE, sent.content_type.clone()),
        (CONTENT_DISPOSITION, sent.disposition.clone()),
        (CONTENT_LENGTH, part.map_or(size, Part::size).to_string()),
        (ACCEPT_RANGES, "bytes".to_owned()),
    ];
    Ok((status, common, range, about, body(content)).into_response())
}
/// Reads as fast as the client does, and stops when it goes away.
fn body(mut content: Box<dyn Read + Send>) -> Body {
    let (sender, mut receiver) = mpsc::channel::<io::Result<Bytes>>(2);
    spawn_blocking(move || {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let part = match content.read(&mut buffer) {
                Ok(0) => return,
                Ok(count) => Ok(Bytes::copy_from_slice(&buffer[..count])),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => Err(error),
            };
            let is_over = part.is_err();
            if sender.blocking_send(part).is_err() || is_over {
                return;
            }
        }
    });
    Body::from_stream(poll_fn(move |context| receiver.poll_recv(context)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        let part = |first, last| Wanted::Part(Part { first, last });
        assert_eq!(wanted(None, 10), Wanted::All);
        assert_eq!(wanted(Some("bytes=2-4"), 10), part(2, 4));
        assert_eq!(wanted(Some("bytes=2-"), 10), part(2, 9));
        assert_eq!(wanted(Some("bytes=-3"), 10), part(7, 9));
        assert_eq!(wanted(Some("bytes=-30"), 10), part(0, 9));
        assert_eq!(wanted(Some("bytes=5-99"), 10), part(5, 9));
        assert_eq!(wanted(Some("bytes=10-"), 10), Wanted::Nothing);
        assert_eq!(wanted(Some("bytes=-0"), 10), Wanted::Nothing);
        assert_eq!(wanted(Some("bytes=0-1,4-5"), 10), Wanted::All);
        assert_eq!(wanted(Some("bytes=+1-2"), 10), Wanted::All);
        assert_eq!(wanted(Some("bytes=0-"), 0), Wanted::Nothing);
    }
}
