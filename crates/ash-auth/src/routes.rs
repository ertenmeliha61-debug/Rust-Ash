use crate::actions::{self, input_of};
use crate::extension::Auth;
use crate::oauth::{Callback, Client, TIME};
use crate::options::Options;
use crate::session::{self, ACCESS};
use crate::settings::Settings;
use crate::user::{Account, Owner};
use crate::{api_key, cookie, token};
use ash::http::{RequestExt, RequestScope};
use ash::{ActionInput, AshError, Changeset, Domain, Map, Opts, Record, Resource, Result, Value};
use ash_api::{Api, ClientError, Problem, Selection, Status};
use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Path, Query, Request, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, HeaderMap, HeaderValue, LOCATION, RETRY_AFTER, SET_COOKIE,
    WWW_AUTHENTICATE,
};
use axum::http::{StatusCode, request::Parts};
use axum::middleware::{FromFnLayer, Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json as JsonAnswer, Router};
use serde_json::{Map as JsonMap, Value as Json, json};
use std::fmt;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

/// The routes for signing in, and the [layer](AuthRoutes::layer) that finds out who has sent a request.
///
/// ```no_run
/// use ash::prelude::*;
/// use ash_api::Expose;
/// use ash_auth::{Auth, AuthRoutes, Settings};
///
/// resource! {
///     pub User, domain: Accounts, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Auth, Expose];
///     api { actions [:read] }
///     auth { password identity: :email }
///     attributes { uuid_primary_key :id  attribute :email, :ci_string, public?: true, allow_nil?: false }
///     identities { identity :unique_email, [:email], pre_check_with: Accounts }
///     actions { defaults [:read] }
///     policies { policy action_type(:read) { authorize_if expr(id == ^actor(:id)) } }
/// }
/// domain! { pub Accounts; resources { resource User } }
///
/// # fn main() -> ash::Result<()> {
/// let auth = AuthRoutes::new([Accounts::domain()], Settings::new())?;
/// // Your other routes are behind the layer, too.
/// let app: axum::Router = axum::Router::new().nest("/auth", auth.router()).layer(auth.layer());
/// # Ok(())
/// # }
/// ```
///
/// Cheap to clone.
#[derive(Clone)]
pub struct AuthRoutes(Arc<Inner>);
struct Inner {
    users: Resource,
    options: Options,
    settings: Settings,
    clients: Vec<Client>,
    /// Shows users. It serves no action.
    api: Api,
}
impl fmt::Debug for AuthRoutes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AuthRoutes({:?})", self.0.users)
    }
}

type Answered = Pin<Box<dyn Future<Output = Response> + Send>>;
type Identify = fn(State<AuthRoutes>, Request, Next) -> Answered;
/// What [`AuthRoutes::layer`] returns, for [`Router::layer`].
pub type AuthLayer = FromFnLayer<Identify, AuthRoutes, (State<AuthRoutes>, Request)>;

/// Who has sent the request, and how that is known.
#[derive(Clone)]
struct Identified {
    user: Arc<Record>,
    by: By,
}
#[derive(Clone)]
enum By {
    /// The id of a session.
    Session(String),
    /// The id of an API key.
    ApiKey(String),
}
/// The layer has looked at the request.
#[derive(Clone)]
struct Checked(Option<Identified>);

enum Credential {
    Cookie(String),
    Access(String),
    ApiKey(String),
}

impl AuthRoutes {
    /// For the one resource in these domains that has the extension [`Auth`].
    pub fn new(
        domains: impl IntoIterator<Item = Domain>,
        settings: Settings,
    ) -> Result<AuthRoutes> {
        let resources = domains.into_iter().flat_map(|domain| domain.resources().iter().copied());
        let users: Vec<Resource> =
            resources.filter(|resource| resource.section("auth").is_some()).collect();
        let [users] = users[..] else {
            let message = format!(
                "`AuthRoutes` needs one resource with the extension {Auth:?}, and there are {}",
                users.len()
            );
            return Err(AshError::framework(message));
        };
        users.verify()?;
        let options = Options::of(users).expect("it has the section");
        let clients = options.providers.iter();
        let clients = clients.map(|provider| Client::new(users, provider, &settings));
        let clients = clients.collect::<Result<_>>()?;
        let api = Api::new(std::iter::empty::<ash::manifest::ActionEntrypoint>())?;
        Ok(AuthRoutes(Arc::new(Inner { users, options, settings, clients, api })))
    }

    /// The name of the cookie, for `ash_server::Settings`: `session_cookie`.
    pub fn cookie_name(&self) -> String {
        self.0.settings.cookie_name(&self.0.settings.cookie)
    }

    /// Finds out who has sent a request, from an API key, an access token or the cookie of a session, in this order. The user
    /// is read for every request, and becomes the actor of its actions. `context[:shared]` has the `session_id` or
    /// `api_key_id`, which can not be used to sign in.
    ///
    /// A key or token that does not work is answered with 401. A session that has ended is nobody.
    pub fn layer(&self) -> AuthLayer {
        let identify: Identify = |state, request, next| Box::pin(identify(state, request, next));
        from_fn_with_state(self.clone(), identify)
    }

    /// The routes. They work with and without the [layer](AuthRoutes::layer) around them.
    pub fn router(&self) -> Router {
        let mut router = Router::new()
            .route("/me", get(me))
            .route("/sign-out", post(sign_out))
            .route("/sign-out-everywhere", post(sign_out_everywhere))
            .route("/token/refresh", post(refresh));
        if self.0.options.password.is_some() {
            router = router
                .route("/register", post(register))
                .route("/sign-in", post(sign_in))
                .route("/token", post(get_tokens))
                .route("/password/change", post(change_password));
        }
        if self.0.options.reset.is_some() {
            router = router
                .route("/password/forgot", post(forgot_password))
                .route("/password/reset", post(reset_password));
        }
        if !self.0.clients.is_empty() {
            router = router
                .route("/oauth/{provider}", get(start_oauth))
                .route("/oauth/{provider}/callback", get(finish_oauth));
        }
        let router = router.layer(DefaultBodyLimit::max(64 * 1024)).with_state(self.clone());
        router.layer(self.layer())
    }
}

// --------------------------------------------------------------------------------------- Who it is

async fn identify(State(auth): State<AuthRoutes>, mut request: Request, next: Next) -> Response {
    if request.extensions().get::<Checked>().is_some() {
        return next.run(request).await;
    }
    let credential = auth.0.credential(request.headers());
    let is_cookie = matches!(credential, None | Some(Credential::Cookie(_)));
    let found = match credential {
        Some(credential) => {
            let inner = auth.0.clone();
            blocking(move || Ok(inner.identify(&credential)?)).await
        }
        None => Ok(None),
    };
    let found = match found {
        Err(error) => return refuse(error),
        Ok(None) if !is_cookie => {
            let problem = Problem::new("invalid_token", "the token or key does not work");
            let mut response = refuse(ClientError::new(Status::Unauthenticated, problem));
            let bearer = HeaderValue::from_static("Bearer error=\"invalid_token\"");
            response.headers_mut().insert(WWW_AUTHENTICATE, bearer);
            return response;
        }
        Ok(found) => found,
    };
    match &found {
        Some(Identified { user, by }) => {
            request.set_actor(Record::clone(user));
            match by {
                By::Session(id) => request.share("session_id", id.as_str()),
                By::ApiKey(id) => request.share("api_key_id", id.as_str()),
            }
        }
        None if request.actor().is_none() => request.set_actor(Value::Nil),
        None => {}
    }
    request.extensions_mut().insert(Checked(found));
    next.run(request).await
}
impl Inner {
    fn credential(&self, headers: &HeaderMap) -> Option<Credential> {
        let text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
        let bearer = text(AUTHORIZATION.as_str()).and_then(|value| value.split_once(' '));
        let bearer = bearer.filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"));
        for given in [bearer.map(|(_, token)| token.trim()), text("x-api-key")] {
            match given {
                Some(key) if key.starts_with(api_key::PREFIX) => {
                    return Some(Credential::ApiKey(key.to_owned()));
                }
                Some(access) if access.starts_with(ACCESS) => {
                    return Some(Credential::Access(access.to_owned()));
                }
                // Something that others look at.
                _ => {}
            }
        }
        let name = self.settings.cookie_name(&self.settings.cookie);
        cookie::find(headers, &name).map(|cookie| Credential::Cookie(cookie.to_owned()))
    }
    fn identify(&self, credential: &Credential) -> Result<Option<Identified>> {
        let id = match credential {
            Credential::ApiKey(key) => {
                let Some((owner, id)) = api_key::find(self.users, key)? else { return Ok(None) };
                let account = owner.find(self.users, &self.options)?;
                let identified = |account: Account| Identified {
                    user: Arc::new(account.user),
                    by: By::ApiKey(id),
                };
                return Ok(account.map(identified));
            }
            Credential::Access(access) => session::of_access(access)?,
            Credential::Cookie(secret) => Some(token::hash(secret)),
        };
        let Some(id) = id else { return Ok(None) };
        let Some(account) = self.account_of_session(&id)? else { return Ok(None) };
        Ok(Some(Identified { user: Arc::new(account.user), by: By::Session(id) }))
    }
    /// The user of a session that goes on.
    fn account_of_session(&self, id: &str) -> Result<Option<Account>> {
        let Some(session) = session::find(id)? else { return Ok(None) };
        let account = session.user.find(self.users, &self.options)?;
        let account = account.filter(|account| token::same(&account.stamp(), &session.stamp));
        if account.is_some() {
            session::renew(id, &session)?;
        }
        Ok(account)
    }
}

// ----------------------------------------------------------------------------- Requests and answers

/// What the actions get to know about a request.
struct Who {
    scope: RequestScope,
    headers: HeaderMap,
    identified: Option<Identified>,
}
impl Who {
    fn of(parts: &Parts) -> Who {
        let checked = parts.extensions.get::<Checked>();
        let identified = checked.and_then(|checked| checked.0.clone());
        Who { scope: parts.scope(), headers: parts.headers.clone(), identified }
    }
    fn opts(&self) -> Opts {
        Opts::from(self.scope.clone()).apply_scope().authorize(false)
    }
    fn signed_in(&self) -> Result<&Identified, ClientError> {
        let problem = || Problem::new("unauthenticated", "sign in first");
        let error = || ClientError::new(Status::Unauthenticated, problem());
        self.identified.as_ref().ok_or_else(error)
    }
}
impl<S: Send + Sync> FromRequestParts<S> for Who {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Who, Self::Rejection> {
        Ok(Who::of(parts))
    }
}
/// The JSON object of a request. Pages of other sites can not send one without asking the browser first.
struct Input(Map);
impl<S: Send + Sync> FromRequest<S> for Input {
    type Rejection = Response;
    async fn from_request(request: Request, state: &S) -> Result<Input, Response> {
        let body = JsonAnswer::<JsonMap<String, Json>>::from_request(request, state).await;
        let JsonAnswer(object) = body.map_err(|rejection| {
            let problem = Problem::new("invalid_json", "send a JSON object, as application/json");
            let body = JsonAnswer(ClientError::invalid(problem).to_json());
            (rejection.status(), body).into_response()
        })?;
        Ok(Input(Value::from(Json::Object(object)).as_map().cloned().unwrap_or_default()))
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ClientError> + Send + 'static,
) -> Result<T, ClientError> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|_| Err(ClientError::internal("signing in has panicked")))
}
async fn answer(work: impl FnOnce() -> Result<Response, ClientError> + Send + 'static) -> Response {
    blocking(work).await.map_or_else(refuse, without_cache)
}
fn refuse(error: ClientError) -> Response {
    let status = StatusCode::from_u16(error.status.http_code());
    let status = status.unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = (status, JsonAnswer(error.to_json())).into_response();
    if let Some(seconds) = error.retry_after {
        response.headers_mut().insert(RETRY_AFTER, seconds.into());
    }
    without_cache(response)
}
fn without_cache(mut response: Response) -> Response {
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
fn done() -> Response {
    StatusCode::NO_CONTENT.into_response()
}
fn redirect(to: &str) -> Response {
    match HeaderValue::from_str(to) {
        Ok(to) => (StatusCode::SEE_OTHER, [(LOCATION, to)]).into_response(),
        Err(_) => refuse(ClientError::internal("an address is not valid for a redirect")),
    }
}

// ------------------------------------------------------------------------------------------ Routes

impl Inner {
    fn run(&self, action: &str, input: Map, who: &Who) -> Result<Value> {
        let input = ActionInput::for_action(self.users, action, input, who.opts());
        ash::run_action(input, who.opts())
    }
    fn check_password(&self, input: Map, who: &Who) -> Result<Record, ClientError> {
        let user = self.run(actions::SIGN_IN, input, who).map_err(|error| {
            if !actions::is_wrong_password(&error) {
                return ClientError::from(error);
            }
            let problem = Problem::new("wrong_credentials", "the address or the password is wrong");
            ClientError::new(Status::Unauthenticated, problem)
        })?;
        let user = user.as_record().cloned();
        user.ok_or_else(|| ClientError::internal("signing in did not find a user"))
    }
    /// As the actor would read it, or only the key when there is no policy for that.
    fn show(&self, user: &Record) -> Json {
        let key = Value::map(user.primary_key());
        let opts = Opts::new().actor(user).authorize(true);
        match ash::get_optional(self.users, key.clone(), opts) {
            Ok(Some(user)) => self.api.show(&user, &Selection::default()),
            _ => key.to_json(),
        }
    }
    fn account(&self, user: &Record) -> Result<Account, ClientError> {
        let account = Owner::of(user).find(self.users, &self.options)?;
        let problem = || Problem::new("forbidden", "this account can not sign in");
        account.ok_or_else(|| ClientError::new(Status::Forbidden, problem()))
    }
    /// A new session with a new secret. The one that the browser had ends.
    fn begin(&self, user: &Record, who: &Who) -> Result<HeaderValue, ClientError> {
        let settings = &self.settings;
        let name = settings.cookie_name(&settings.cookie);
        if let Some(old) = cookie::find(&who.headers, &name) {
            session::end(&token::hash(old))?;
        }
        let secret = token::random();
        session::begin(&token::hash(&secret), &self.account(user)?, settings.browser)?;
        Ok(cookie::set(settings, &settings.cookie, &secret, settings.browser.most))
    }
    fn signed_in(
        &self,
        status: StatusCode,
        user: &Record,
        who: &Who,
    ) -> Result<Response, ClientError> {
        let cookie = self.begin(user, who)?;
        let body = JsonAnswer(json!({ "user": self.show(user) }));
        Ok((status, [(SET_COOKIE, cookie)], body).into_response())
    }
    fn tokens(&self, session: &str) -> Result<Response, ClientError> {
        let (access_time, idle) = (self.settings.access_time, self.settings.app.idle);
        let tokens = session::give_tokens(session, access_time, idle)?;
        let body = json!({
            "access_token": tokens.access,
            "token_type": "Bearer",
            "expires_in": access_time.as_secs(),
            "refresh_token": tokens.refresh,
        });
        Ok(JsonAnswer(body).into_response())
    }
    fn without_cookie(&self) -> Response {
        let settings = &self.settings;
        let gone = cookie::set(settings, &settings.cookie, "", Duration::ZERO);
        (StatusCode::NO_CONTENT, [(SET_COOKIE, gone)]).into_response()
    }
}

async fn register(State(auth): State<AuthRoutes>, who: Who, Input(input): Input) -> Response {
    answer(move || {
        let users = auth.0.users;
        let changeset = Changeset::for_create(users, actions::REGISTER, input, who.opts());
        let user = ash::create(changeset, who.opts())?;
        auth.0.signed_in(StatusCode::CREATED, &user, &who)
    })
    .await
}
async fn sign_in(State(auth): State<AuthRoutes>, who: Who, Input(input): Input) -> Response {
    answer(move || {
        let user = auth.0.check_password(input, &who)?;
        auth.0.signed_in(StatusCode::OK, &user, &who)
    })
    .await
}
async fn me(State(auth): State<AuthRoutes>, who: Who) -> Response {
    answer(move || {
        let user = auth.0.show(&who.signed_in()?.user);
        Ok(JsonAnswer(json!({ "user": user })).into_response())
    })
    .await
}
async fn sign_out(State(auth): State<AuthRoutes>, who: Who) -> Response {
    answer(move || {
        if let Some(Identified { by: By::Session(id), .. }) = &who.identified {
            session::end(id)?;
        }
        Ok(auth.0.without_cookie())
    })
    .await
}
async fn sign_out_everywhere(State(auth): State<AuthRoutes>, who: Who) -> Response {
    answer(move || {
        session::end_all(&Owner::of(&who.signed_in()?.user))?;
        Ok(auth.0.without_cookie())
    })
    .await
}

async fn get_tokens(State(auth): State<AuthRoutes>, who: Who, Input(input): Input) -> Response {
    answer(move || {
        let user = auth.0.check_password(input, &who)?;
        let id = token::random();
        session::begin(&id, &auth.0.account(&user)?, auth.0.settings.app)?;
        auth.0.tokens(&id)
    })
    .await
}
async fn refresh(State(auth): State<AuthRoutes>, Input(input): Input) -> Response {
    answer(move || {
        let problem = || Problem::new("invalid_token", "the refresh token does not work");
        let invalid = || ClientError::new(Status::Unauthenticated, problem());
        let given = input.get_name("refresh_token").and_then(Value::as_text);
        let idle = auth.0.settings.app.idle;
        let id = session::use_refresh(given.ok_or_else(invalid)?, idle)?.ok_or_else(invalid)?;
        auth.0.account_of_session(&id)?.ok_or_else(invalid)?;
        auth.0.tokens(&id)
    })
    .await
}

async fn change_password(State(_): State<AuthRoutes>, who: Who, Input(input): Input) -> Response {
    answer(move || {
        let user = &*who.signed_in()?.user;
        let changeset = Changeset::for_update(user, actions::CHANGE, input, who.opts());
        ash::update(changeset, who.opts())?;
        Ok(done())
    })
    .await
}
async fn forgot_password(
    State(auth): State<AuthRoutes>,
    who: Who,
    Input(input): Input,
) -> Response {
    answer(move || {
        auth.0.run(actions::FORGOT, input, &who)?;
        Ok(StatusCode::ACCEPTED.into_response())
    })
    .await
}
async fn reset_password(State(auth): State<AuthRoutes>, who: Who, Input(input): Input) -> Response {
    answer(move || {
        auth.0.run(actions::RESET, input, &who)?;
        Ok(done())
    })
    .await
}

/// The cookie that lives between the two requests of signing in with another service.
const FLOW: &str = "oauth";

#[derive(serde::Deserialize)]
struct Start {
    return_to: Option<String>,
}
async fn start_oauth(
    State(auth): State<AuthRoutes>,
    Path(name): Path<String>,
    Query(start): Query<Start>,
) -> Response {
    answer(move || {
        let (url, flow) = auth.0.client(&name)?.start(start.return_to.as_deref())?;
        let mut response = redirect(&url);
        let cookie = cookie::set(&auth.0.settings, FLOW, &flow, TIME);
        response.headers_mut().append(SET_COOKIE, cookie);
        Ok(response)
    })
    .await
}
async fn finish_oauth(
    State(auth): State<AuthRoutes>,
    Path(name): Path<String>,
    Query(callback): Query<Callback>,
    who: Who,
) -> Response {
    answer(move || {
        let inner = &auth.0;
        let mut response = match (inner.finish(&name, callback, &who), &inner.settings.error_page) {
            (Err(error), Some(page)) => {
                let code = error.problems.first().map_or("internal", |problem| problem.code);
                redirect(&format!("{page}?error={code}"))
            }
            (Err(error), None) => refuse(error),
            (Ok(response), _) => response,
        };
        let gone = cookie::set(&inner.settings, FLOW, "", Duration::ZERO);
        response.headers_mut().append(SET_COOKIE, gone);
        Ok(response)
    })
    .await
}
impl Inner {
    fn client(&self, name: &str) -> Result<&Client, ClientError> {
        let client = self.clients.iter().find(|client| client.provider.name.as_str() == name);
        client.ok_or_else(ClientError::not_found)
    }
    fn finish(&self, name: &str, callback: Callback, who: &Who) -> Result<Response, ClientError> {
        let client = self.client(name)?;
        let flow = cookie::find(&who.headers, &self.settings.cookie_name(FLOW));
        let (profile, return_to) = client.finish(flow, callback)?;
        let input = input_of(&profile, &client.provider);
        let user = self.run(&client.provider.action(), input, who)?;
        let user =
            user.as_record().ok_or_else(|| ClientError::internal("there is no user at all"))?;
        let mut response = redirect(&return_to);
        response.headers_mut().append(SET_COOKIE, self.begin(user, who)?);
        Ok(response)
    }
}
