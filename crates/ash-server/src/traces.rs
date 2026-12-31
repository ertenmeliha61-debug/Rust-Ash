//! Spans of actions for a collector of OpenTelemetry, as OTLP over HTTP with JSON.

use crate::Error;
use ash::config::{LogLevel, log};
use ash::tracer::{SpanType, Tracer, TracerRef};
use ash::{AshError, Map, Value};
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Span {
    trace: u128,
    id: u64,
    parent: Option<u64>,
    name: String,
    begin: u128,
    end: u128,
    attributes: Vec<(&'static str, String)>,
    /// The name of the error. Its text can have values that nobody else may see.
    error: Option<String>,
}
enum Message {
    Span(Box<Span>),
    /// Send everything now, and say when it is done.
    Flush(SyncSender<()>),
}
/// Spans that wait to be sent. When there are more, they are lost.
const WAITING: usize = 10_000;
const AT_ONCE: usize = 500;
static SENDER: OnceLock<SyncSender<Message>> = OnceLock::new();

/// Sends the spans of all actions of the process to a collector. Only the first call has an effect.
pub(crate) fn send_to(url: &str, service: &str) -> Result<(), Error> {
    let target = Target::parse(url).ok_or_else(|| {
        Error::new(
            "`server.traces_url` has to be like `http://127.0.0.1:4318`. A collector on this machine can send \
             the traces on with https",
        )
    })?;
    if SENDER.get().is_some() {
        return Ok(());
    }
    let (sender, receiver) = sync_channel(WAITING);
    let service = service.to_owned();
    let thread = thread::Builder::new().name("ash-traces".to_owned());
    let started = thread.spawn(move || send_all(&receiver, &target, &service));
    started.map_err(|error| Error::new(format!("there is no thread for the traces: {error}")))?;
    if SENDER.set(sender).is_ok() {
        ash::config::update(|config| config.tracer.push(TracerRef::new(Spans)));
    }
    Ok(())
}
/// Waits until everything was sent. Blocks for some seconds at most.
pub(crate) fn flush() {
    let Some(sender) = SENDER.get() else { return };
    let (done, is_done) = sync_channel(1);
    if sender.try_send(Message::Flush(done)).is_ok() {
        let _ = is_done.recv_timeout(Duration::from_secs(5));
    }
}

fn send_all(receiver: &Receiver<Message>, target: &Target, service: &str) {
    let mut waiting: Vec<Span> = vec![];
    let mut complained: Option<Instant> = None;
    loop {
        let message = receiver.recv_timeout(Duration::from_secs(1));
        let done = match message {
            Ok(Message::Span(span)) => {
                waiting.push(*span);
                if waiting.len() < AT_ONCE {
                    continue;
                }
                None
            }
            Ok(Message::Flush(done)) => Some(done),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if !waiting.is_empty() {
            let body = to_json(&waiting, service).to_string();
            waiting.clear();
            let is_new = complained.is_none_or(|time| time.elapsed() > Duration::from_secs(60));
            if let Err(error) = target.post(&body)
                && is_new
            {
                complained = Some(Instant::now());
                log(LogLevel::Warn, &format!("traces are lost, the collector failed: {error}"));
            }
        }
        if let Some(done) = done {
            let _ = done.send(());
        }
    }
}
fn to_json(spans: &[Span], service: &str) -> Json {
    let text = |key: &str, value: &str| json!({"key": key, "value": {"stringValue": value}});
    let spans = spans.iter().map(|span| {
        let attributes = span.attributes.iter().map(|(name, value)| text(name, value));
        let mut json = json!({
            "traceId": format!("{:032x}", span.trace),
            "spanId": format!("{:016x}", span.id),
            "name": span.name,
            "kind": 1,
            "startTimeUnixNano": span.begin.to_string(),
            "endTimeUnixNano": span.end.to_string(),
            "attributes": attributes.collect::<Vec<_>>(),
        });
        if let Some(parent) = span.parent {
            json["parentSpanId"] = format!("{parent:016x}").into();
        }
        if let Some(error) = &span.error {
            json["status"] = json!({"code": 2, "message": error});
        }
        json
    });
    json!({"resourceSpans": [{
        "resource": {"attributes": [text("service.name", service)]},
        "scopeSpans": [{"scope": {"name": "ash"}, "spans": spans.collect::<Vec<_>>()}],
    }]})
}

struct Target {
    /// With the port.
    host: String,
    path: String,
}
impl Target {
    fn parse(url: &str) -> Option<Target> {
        let rest = url.strip_prefix("http://")?;
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        let is_fine = |c: char| c.is_ascii_graphic();
        if host.is_empty() || !rest.chars().all(is_fine) || host.contains('@') {
            return None;
        }
        let has_port = host.rsplit_once(':').is_some_and(|(_, port)| port.parse::<u16>().is_ok());
        let host = if has_port { host.to_owned() } else { format!("{host}:4318") };
        let path = if path.is_empty() { "v1/traces" } else { path };
        Some(Target { host, path: format!("/{path}") })
    }
    fn post(&self, body: &str) -> std::io::Result<()> {
        let time = Some(Duration::from_secs(2));
        let mut last = std::io::Error::other("its name has no address");
        for address in self.host.to_socket_addrs()? {
            let mut stream = match TcpStream::connect_timeout(&address, Duration::from_secs(2)) {
                Ok(stream) => stream,
                Err(error) => {
                    last = error;
                    continue;
                }
            };
            stream.set_read_timeout(time)?;
            stream.set_write_timeout(time)?;
            let head = format!(
                "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                self.path,
                self.host,
                body.len()
            );
            stream.write_all(head.as_bytes())?;
            stream.write_all(body.as_bytes())?;
            // `HTTP/1.1 200`
            let mut answer = [0; 12];
            stream.read_exact(&mut answer)?;
            return match &answer[9..10] {
                b"2" => Ok(()),
                _ => Err(std::io::Error::other(String::from_utf8_lossy(&answer))),
            };
        }
        Err(last)
    }
}

struct Spans;
#[derive(Default)]
struct Current {
    /// The span of another thread that this one works for.
    outside: Option<(u128, u64)>,
    open: Vec<Span>,
}
impl Current {
    fn place(&self) -> Option<(u128, u64)> {
        self.open.last().map(|span| (span.trace, span.id)).or(self.outside)
    }
}
thread_local! {
    static CURRENT: RefCell<Current> = const { RefCell::new(Current { outside: None, open: vec![] }) };
}
fn now() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()
}
fn random() -> u128 {
    uuid::Uuid::new_v4().as_u128()
}
fn set_error(error: &AshError) {
    CURRENT.with_borrow_mut(|current| {
        if let Some(span) = current.open.last_mut() {
            span.error = Some(error.name().to_string());
        }
    });
}
impl Tracer for Spans {
    fn start_span(&self, _: &SpanType, name: &str) {
        CURRENT.with_borrow_mut(|current| {
            let place = current.place();
            current.open.push(Span {
                trace: place.map_or_else(random, |(trace, _)| trace),
                // The lower half of a random UUID begins with two bits that are always the same.
                id: (random() as u64).rotate_left(7) ^ (random() >> 64) as u64,
                parent: place.map(|(_, id)| id),
                name: name.to_owned(),
                begin: now(),
                end: 0,
                attributes: vec![],
                error: None,
            });
        });
    }
    fn stop_span(&self) {
        let Some(mut span) = CURRENT.with_borrow_mut(|current| current.open.pop()) else { return };
        span.end = now();
        if let Some(sender) = SENDER.get() {
            let _ = sender.try_send(Message::Span(Box::new(span)));
        }
    }
    /// As in the header `traceparent`.
    fn get_span_context(&self) -> Value {
        match CURRENT.with_borrow(Current::place) {
            Some((trace, id)) => format!("00-{trace:032x}-{id:016x}-01").into(),
            None => Value::Nil,
        }
    }
    fn set_span_context(&self, context: Value) {
        let parse = |text: &str| {
            let mut parts = text.split('-').skip(1);
            let trace = u128::from_str_radix(parts.next()?, 16).ok()?;
            Some((trace, u64::from_str_radix(parts.next()?, 16).ok()?))
        };
        let outside = context.as_str().and_then(parse);
        CURRENT.with_borrow_mut(|current| current.outside = outside);
    }
    fn set_metadata(&self, _: &SpanType, metadata: &Map) {
        let text = |name: &str| match metadata.get_name(name)? {
            Value::Nil => None,
            value => match value.as_resource() {
                Some(resource) => Some(resource.name().to_string()),
                None => Some(value.to_string()),
            },
        };
        // Not the actor and the tenant, which are personal.
        let names = [("ash.resource", "resource"), ("ash.action", "action")];
        let attributes = names.iter().filter_map(|(key, name)| Some((*key, text(name)?))).collect();
        CURRENT.with_borrow_mut(|current| {
            if let Some(span) = current.open.last_mut() {
                span.attributes = attributes;
            }
        });
    }
    fn set_error(&self, error: &AshError) {
        set_error(error);
    }
    fn set_handled_error(&self, error: &AshError) {
        set_error(error);
    }
    /// Without the small parts that each action has many of.
    fn trace_type(&self, type_: &SpanType) -> bool {
        use SpanType::*;
        !matches!(type_, Changeset | Query | Change | Validation | Preparation | Calculate)
    }
}
