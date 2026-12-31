use crate::signature::{Scheme, standard_key};
use ash::config::{LogLevel, log};
use ash::describe::{ActionDescription, Said, Trigger, TriggerKind};
use ash::error::ErrorClass;
use ash::http::{RequestExt, RequestScope};
use ash::later::Later;
use ash::prelude::*;
use ash::resource::verifiers::Verifier;
use ash::resource::{Action, ActionType, EntitySpec, Extension, SectionSpec};
use ash::types::{ConstraintKind, ConstraintSpec};
use ash::{AshError, ErrorKind, Opts, Result};
use axum::Router;
use axum::body::{Bytes, to_bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Json as JsonAnswer, Response};
use axum::routing::post;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// The extension for resources with actions that other systems call. Its section `webhooks` has any number of
/// `receive :action`, with these options:
///
/// * `path`: where the [router](webhooks) receives it, such as `/stripe`. Required.
/// * `scheme`: how it is signed, a [`Scheme`]: `:standard`, `:github`, `:stripe` or `:slack`. Required.
/// * `secret`: the name of the variable of the environment that has the secret, and not the secret. Required.
/// * `events`: only these, such as `["invoice.paid"]`. All others are answered with 200, and nothing happens.
/// * `later?`: answers at once, and calls the action in a job.
///
/// The action is a generic one with an argument `payload` for the JSON. When it has arguments with the names `event` and
/// `event_id`, it gets the type of the event and what makes it unique, too.
#[derive(Clone, Copy, Debug)]
pub struct Webhooks;
impl Extension for Webhooks {
    fn name(&self) -> Atom {
        atom!("Ash.Messages.Webhooks")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let schemes = Scheme::NAMES.iter().map(|name| Value::from(Atom::new(name))).collect();
        let events = ConstraintKind::WrapList(Box::new(ConstraintKind::String));
        let receive = EntitySpec::new("receive", &["action"])
            .option(option("action", ConstraintKind::Atom, "The action to call").required())
            .option(option("path", ConstraintKind::String, "Where it is received").required())
            .option(option("scheme", ConstraintKind::OneOf(schemes), "How it is signed").required())
            .option(
                option("secret", ConstraintKind::String, "The variable that has the secret")
                    .required(),
            )
            .option(option("events", events, "Only these events"))
            .option(
                option("later?", ConstraintKind::Bool, "Call the action in a job").default(false),
            );
        vec![SectionSpec::new("webhooks").entity(receive)]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&CanBeReceived]
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        let mine =
            receivers(resource).into_iter().filter(|receiver| receiver.action == action.name);
        mine.fold(ActionDescription::default(), |all, receiver| all.trigger(describe(&receiver)))
    }
}
struct CanBeReceived;
impl Verifier for CanBeReceived {
    fn verify(&self, resource: Resource) -> Result<()> {
        for receiver in receivers(resource) {
            let action = resource.action(receiver.action);
            let action = action.filter(|action| action.type_ == ActionType::Action);
            let is_variable = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
            let problem = match action {
                None => "there is no generic action with this name",
                Some(action) if action.argument("payload").is_none() => {
                    "the action needs an argument `payload`, such as `argument :payload, :map`"
                }
                _ if !receiver.path.starts_with('/') || receiver.path.contains(['{', '*']) => {
                    "`path` has to be a fixed one that begins with `/`"
                }
                _ if receiver.secret.is_empty() || !receiver.secret.chars().all(is_variable) => {
                    "`secret` has to be the name of a variable of the environment, such as \
                     `STRIPE_SECRET`, and not the secret"
                }
                _ => continue,
            };
            let message = format!("`{}`: {problem}", receiver.action);
            return Err(resource.error(&["webhooks", "receive"], message));
        }
        Ok(())
    }
}

/// One `receive` of a resource.
#[derive(Clone)]
struct Receiver {
    resource: Resource,
    action: Atom,
    path: String,
    scheme: Scheme,
    /// The name of the variable.
    secret: String,
    events: Vec<String>,
    later: bool,
}
fn receivers(resource: Resource) -> Vec<Receiver> {
    let receive = |entity: &ash::resource::DslEntity| {
        let text = |name: &str| Some(entity.option(name)?.as_text()?.to_owned());
        let events = entity.option("events").and_then(Value::as_list).unwrap_or_default();
        Some(Receiver {
            resource,
            action: entity.options.get_atom("action")?,
            path: text("path")?,
            scheme: Scheme::from_name(entity.options.get_atom("scheme")?.as_str())?,
            secret: text("secret")?,
            events: events.iter().filter_map(|event| Some(event.as_text()?.to_owned())).collect(),
            later: entity.option("later?") == Some(&Value::Bool(true)),
        })
    };
    let section = resource.section("webhooks");
    section
        .into_iter()
        .flat_map(|section| section.entities("receive"))
        .filter_map(receive)
        .collect()
}

fn describe(receiver: &Receiver) -> Trigger {
    let title = Said::new(
        "{sender}에서 이벤트가 오면",
        "{sender} からイベントが届いたとき",
        "When {sender} sends an event",
        "收到 {sender} 的事件時",
        "收到 {sender} 的事件时",
    );
    let title = match receiver.scheme {
        Scheme::Github => title.with("sender", Said::own("GitHub")),
        Scheme::Stripe => title.with("sender", Said::own("Stripe")),
        Scheme::Slack => title.with("sender", Said::own("Slack")),
        Scheme::Standard => Said::new(
            "다른 시스템에서 이벤트가 오면",
            "ほかのシステムからイベントが届いたとき",
            "When another system sends an event",
            "收到其他系統的事件時",
            "收到其他系统的事件时",
        ),
    };
    let signature = match receiver.scheme {
        Scheme::Github => Said::new(
            "{secret} 값으로 서명을 확인하고, 맞지 않으면 401로 거절합니다",
            "{secret} で署名を確認し、正しくなければ 401 で拒否します",
            "Its signature is checked with {secret}, and refused with 401 when it is wrong",
            "以 {secret} 驗證簽章，不符就回 401 拒絕",
            "用 {secret} 验证签名，不符则返回 401 拒绝",
        ),
        _ => Said::new(
            "{secret} 값으로 서명을 확인하고, 맞지 않거나 5분이 지났으면 401로 거절합니다",
            "{secret} で署名を確認し、正しくないものや 5 分より古いものは 401 で拒否します",
            "Its signature is checked with {secret}, and refused with 401 when it is wrong or older than 5 minutes",
            "以 {secret} 驗證簽章，不符或超過 5 分鐘就回 401 拒絕",
            "用 {secret} 验证签名，不符或超过 5 分钟则返回 401 拒绝",
        ),
    };
    let mut notes = vec![
        signature.with("secret", receiver.secret.as_str()),
        Said::new(
            "같은 이벤트가 다시 와도 한 번만 처리합니다",
            "同じイベントがもう一度届いても、処理は一度だけです",
            "An event that arrives again is not handled twice",
            "同一個事件重複送來，也只會處理一次",
            "同一个事件重复发来，也只会处理一次",
        ),
    ];
    if !receiver.events.is_empty() {
        let only = Said::new(
            "처리하는 이벤트: {events}",
            "処理するイベント: {events}",
            "Only these events: {events}",
            "只處理這些事件：{events}",
            "只处理这些事件：{events}",
        );
        notes.push(only.with("events", receiver.events.join(", ")));
    }
    if receiver.later {
        notes.push(Said::new(
            "먼저 응답하고, 처리는 작업으로 넘깁니다",
            "先に応答し、処理はジョブに任せます",
            "It is answered at once, and handled in a job",
            "先回應，再交由背景工作處理",
            "先响应，再交给后台任务处理",
        ));
    }
    Trigger {
        kind: TriggerKind::Webhook,
        name: Atom::new(&receiver.path),
        title,
        code: Some(receiver.path.clone()),
        timezone: None,
        condition: None,
        notes,
    }
}

/// Receives the webhooks of all resources of some domains that have the extension [`Webhooks`]. The secrets come from the
/// variables of the environment. One that is missing is an error.
///
/// ```no_run
/// use ash::prelude::*;
/// use ash_messages::Webhooks;
///
/// resource! {
///     pub Payment, domain: Shop, data_layer: Ets, extensions: [Webhooks];
///     webhooks { receive :succeeded, path: "/stripe", scheme: :stripe, secret: "STRIPE_SECRET" }
///     attributes { uuid_primary_key :id }
///     actions {
///         action :succeeded {
///             argument :payload, :map, allow_nil?: false
///             run |input, _| {
///                 println!("{}", input.get_argument("payload"));
///                 Ok(())
///             }
///         }
///     }
/// }
/// domain! { pub Shop; resources { resource Payment } }
///
/// # fn main() -> ash::Result<()> {
/// // Receives `POST /webhooks/stripe`.
/// let app: axum::Router =
///     axum::Router::new().nest("/webhooks", ash_messages::webhooks([Shop::domain()])?);
/// # Ok(())
/// # }
/// ```
///
/// Nobody is signed in when another system calls, so the policies of the action are not asked: the signature decides.
pub fn webhooks(domains: impl IntoIterator<Item = Domain>) -> Result<Router> {
    Incoming::new(domains).router()
}

/// [`webhooks`] with options.
#[derive(Clone)]
pub struct Incoming {
    domains: Vec<Domain>,
    secrets: HashMap<String, String>,
    max_size: usize,
}
impl Incoming {
    pub fn new(domains: impl IntoIterator<Item = Domain>) -> Incoming {
        let domains = domains.into_iter().collect();
        Incoming { domains, secrets: HashMap::new(), max_size: 1024 * 1024 }
    }
    /// A secret that does not come from the environment, by the name that the resource gives it.
    pub fn secret(mut self, name: &str, secret: &str) -> Incoming {
        self.secrets.insert(name.to_owned(), secret.to_owned());
        self
    }
    /// The most bytes of a message. 1 MB by default. GitHub sends up to 25 MB.
    pub fn max_size(mut self, bytes: usize) -> Incoming {
        self.max_size = bytes;
        self
    }
    pub fn router(&self) -> Result<Router> {
        let mut router = Router::new();
        let mut paths: Vec<String> = vec![];
        let resources = self.domains.iter().flat_map(|domain| domain.resources());
        for receiver in resources.flat_map(|resource| receivers(*resource)) {
            CanBeReceived.verify(receiver.resource)?;
            let wrong = |problem: &str| {
                let message = format!("`{}`: {problem}", receiver.action);
                receiver.resource.error(&["webhooks", "receive"], message)
            };
            if paths.contains(&receiver.path) {
                return Err(wrong("another action has the same `path`"));
            }
            paths.push(receiver.path.clone());
            let secret = self.secrets.get(&receiver.secret).cloned();
            let secret = secret.or_else(|| std::env::var(&receiver.secret).ok());
            let secret = secret.filter(|secret| !secret.trim().is_empty()).ok_or_else(|| {
                wrong(&format!("set the variable `{}` to the secret", receiver.secret))
            })?;
            if receiver.scheme == Scheme::Standard {
                standard_key(&secret)?;
            }
            let max_size = self.max_size;
            let endpoint = Arc::new(Endpoint { receiver, secret });
            let path = endpoint.receiver.path.clone();
            let answer = move |request| receive(endpoint.clone(), request, max_size);
            router = router.route(&path, post(answer));
        }
        Ok(router)
    }
}
impl fmt::Debug for Incoming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Incoming({:?})", self.domains)
    }
}

struct Endpoint {
    receiver: Receiver,
    secret: String,
}
async fn receive(endpoint: Arc<Endpoint>, request: Request, max_size: usize) -> Response {
    let (parts, body) = request.into_parts();
    let Ok(body) = to_bytes(body, max_size).await else {
        return Answer::new(StatusCode::PAYLOAD_TOO_LARGE, "too large").into_response();
    };
    let work = move || endpoint.receive(&parts.headers, &body, parts.scope());
    let answer = tokio::task::spawn_blocking(work).await;
    answer.unwrap_or(Answer::new(StatusCode::INTERNAL_SERVER_ERROR, "failed")).into_response()
}
/// What the other system gets to know, which is not much.
struct Answer(StatusCode, Json);
impl Answer {
    fn new(status: StatusCode, result: &str) -> Answer {
        Answer(status, json!({ "result": result }))
    }
}
impl IntoResponse for Answer {
    fn into_response(self) -> Response {
        (self.0, JsonAnswer(self.1)).into_response()
    }
}

/// How long an action can take before the same message is accepted again.
const RUNNING: Duration = Duration::from_secs(10 * 60);
/// How long a message is remembered. Others stop to repeat it before that.
const REMEMBERED: Duration = Duration::from_secs(3 * 24 * 60 * 60);

impl Endpoint {
    fn receive(&self, headers: &HeaderMap, body: &Bytes, scope: RequestScope) -> Answer {
        let Receiver { scheme, path, events, .. } = &self.receiver;
        let now = jiff::Timestamp::now().as_second();
        let signed = match scheme.check(&self.secret, headers, body, now) {
            Ok(signed) => signed,
            Err(problem) => {
                log(LogLevel::Warn, &format!("the webhook {path} refuses a message: {problem}"));
                return Answer::new(StatusCode::UNAUTHORIZED, "the signature is not valid");
            }
        };
        let Ok(payload) = serde_json::from_slice::<Json>(body) else {
            return Answer::new(StatusCode::BAD_REQUEST, "not JSON");
        };
        if *scheme == Scheme::Slack && payload["type"] == "url_verification" {
            return Answer(StatusCode::OK, json!({ "challenge": payload["challenge"] }));
        }
        let event = event_of(*scheme, headers, &payload);
        if !events.is_empty() && !event.as_ref().is_some_and(|event| events.contains(event)) {
            return Answer::new(StatusCode::OK, "ignored");
        }
        self.once(&signed.id, || self.call(payload, event, &signed.id, scope)).unwrap_or_else(
            |error| {
                log(LogLevel::Error, &format!("the webhook {path} has failed: {error}"));
                refusal(&error)
            },
        )
    }
    /// Does nothing when a message with this id was handled before, or is right now.
    fn once(&self, id: &str, call: impl FnOnce() -> Result<()>) -> Result<Answer> {
        let store = ash_store::get();
        let hash = Sha256::digest(format!("{}\0{id}", self.receiver.path));
        let key = format!("messages:webhook:{hash:x}");
        let token = format!("running {}", uuid::Uuid::new_v4());
        if !store.put_new(&key, token.as_bytes(), RUNNING)? {
            return Ok(match store.get(&key)?.as_deref() {
                Some(b"done") => Answer::new(StatusCode::OK, "repeated"),
                _ => Answer::new(StatusCode::CONFLICT, "still running"),
            });
        }
        if let Err(error) = call() {
            // It is accepted when it comes again.
            store.remove_if(&key, token.as_bytes())?;
            return Err(error);
        }
        store.put(&key, b"done", REMEMBERED)?;
        Ok(match self.receiver.later {
            true => Answer::new(StatusCode::ACCEPTED, "accepted"),
            false => Answer::new(StatusCode::OK, "done"),
        })
    }
    fn call(
        &self,
        payload: Json,
        event: Option<String>,
        id: &str,
        scope: RequestScope,
    ) -> Result<()> {
        let Receiver { resource, action, later, .. } = self.receiver;
        let mut input = map! { payload: payload };
        let action_def = resource.action(action);
        let has = |name: &str| action_def.is_some_and(|action| action.argument(name).is_some());
        if has("event") {
            input.put("event", event);
        }
        if has("event_id") {
            input.put("event_id", id);
        }
        if later {
            let tenant = scope.tenant.unwrap_or_default();
            return Later::new(resource, action).input(input).tenant(tenant).add().map(drop);
        }
        let opts = Opts { authorize: Some(false), ..Opts::from(scope) };
        ash::run_action(ActionInput::for_action(resource, action, input, opts.clone()), opts)
            .map(drop)
    }
}
fn event_of(scheme: Scheme, headers: &HeaderMap, payload: &Json) -> Option<String> {
    let event = match scheme {
        Scheme::Github => headers.get("x-github-event")?.to_str().ok(),
        Scheme::Slack => payload["event"]["type"].as_str().or(payload["type"].as_str()),
        Scheme::Standard | Scheme::Stripe => payload["type"].as_str(),
    };
    event.map(str::to_owned)
}
/// Other systems try again after any of these.
fn refusal(error: &AshError) -> Answer {
    fn has(error: &AshError, kind: ErrorKind) -> bool {
        error.kind() == kind || error.errors().iter().any(|error| has(error, kind))
    }
    let (status, result) = match error.class() {
        _ if has(error, ErrorKind::UNAVAILABLE) => {
            (StatusCode::SERVICE_UNAVAILABLE, "try again later")
        }
        _ if has(error, ErrorKind::TOO_MANY_REQUESTS) => {
            (StatusCode::TOO_MANY_REQUESTS, "try again later")
        }
        ErrorClass::Invalid | ErrorClass::Forbidden => {
            (StatusCode::UNPROCESSABLE_ENTITY, "not accepted")
        }
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "failed"),
    };
    Answer::new(status, result)
}
