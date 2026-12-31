//! Pages for the people who look after an application in production: its records, and the jobs that run in the
//! background. With the feature `studio`, also how everything works, for the developers among them.
//!
//! ```no_run
//! use ash::http::RequestExt;
//! use ash::prelude::*;
//! use ash_admin::Admin;
//! use axum::extract::Request;
//! use axum::middleware::{Next, from_fn};
//! use axum::Router;
//!
//! resource! {
//!     pub Product, domain: Shop, data_layer: Ets;
//!     resource { labels [ko: "상품", ja: "商品", en: "Product", zh_TW: "商品", zh_CN: "商品"] }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :name, :string, public?: true, allow_nil?: false
//!         attribute :cost, :decimal
//!     }
//!     actions { defaults [:read, :destroy, create: :*, update: :*] }
//! }
//! domain! { pub Shop; resources { resource Product } }
//!
//! # fn main() -> ash::Result<()> {
//! let admin = Admin::new([Shop::domain()])?
//!     .title("Shop")
//!     .allow(|actor| actor["role"] == "staff".into());
//! let app: Router = Router::new()
//!     .nest_service("/admin", admin.router())
//!     // Whoever is signed in. An application finds that out from a cookie or token.
//!     .layer(from_fn(async |mut request: Request, next: Next| {
//!         request.set_actor(map! { name: "Ada", role: "staff" });
//!         next.run(request).await
//!     }));
//! # Ok(())
//! # }
//! ```
//!
//! * **Nobody sees anything without [`Admin::allow`]**, not even the names of the resources.
//! * Everything that somebody does here runs as them, through [`ash_api::Api`], so all policies of the resources
//!   apply as well.
//! * [Owners](Admin::owner) decide who sees which [`Section`]. With the feature `postgres`, that is kept in the database.
//! * Only public fields, arguments and actions are there. Sensitive ones can be filled in, but are never shown.
//!
//! The page contains parts of the component library Aster UI, which has a licence of its own: see
//! `web/vendor/aster/LICENSE`.

mod access;
mod jobs;
mod page;
mod people;
mod permission;
mod records;
mod schema;
mod uploads;

pub use access::Section;
#[cfg(feature = "postgres")]
pub use permission::{Permission, Permissions, TABLE as PERMISSIONS_TABLE};

use access::{Access, Need, Sections, check};
use ash::http::{RequestExt, RequestScope};
use ash::{Domain, Query, Record, Result, Value};
use ash_api::{Api, ClientError, Problem, Status};
use axum::body::Bytes;
use axum::extract::multipart::MultipartRejection;
use axum::extract::{DefaultBodyLimit, Multipart, Request, State};
use axum::http::{Extensions, HeaderMap, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::de::DeserializeOwned;
use serde_json::{Value as Doc, json};
use std::fmt;
use std::ops::Index;
use std::sync::Arc;

/// Who asks, for [`Admin::allow`], or one of the [people](Admin::people). A name that it does not have is `nil`, and no panic.
#[derive(Clone, Debug)]
pub struct Actor(Value);
impl Actor {
    /// Where the name of somebody usually is, the best one first.
    const NAMES: [&str; 5] = ["name", "display_name", "full_name", "username", "email"];

    pub fn value(&self) -> &Value {
        &self.0
    }
    pub fn record(&self) -> Option<&Record> {
        self.0.as_record()
    }
    fn get(&self, name: &str) -> Option<&Value> {
        match &self.0 {
            Value::Record(record) => record.get(name),
            Value::Map(map) => map.get_name(name),
            Value::Struct(value) => value.get(name),
            _ => None,
        }
    }
    /// What to call them on the page.
    fn name(&self) -> Option<&str> {
        let mut texts = Actor::NAMES.iter().filter_map(|name| self.get(name)?.as_text());
        texts.find(|text| !text.trim().is_empty())
    }
}
impl Index<&str> for Actor {
    type Output = Value;
    fn index(&self, name: &str) -> &Value {
        self.get(name).unwrap_or(&Value::Nil)
    }
}
type Rule = Arc<dyn Fn(&Actor) -> bool + Send + Sync>;

/// The pages for some domains. See the [crate](self).
#[derive(Clone)]
pub struct Admin {
    api: Api,
    domains: Vec<Domain>,
    title: String,
    allow: Option<Rule>,
    owner: Option<Rule>,
    developers: Option<Rule>,
    people: Option<Query>,
    /// What everybody has who was given nothing.
    defaults: Sections,
    #[cfg_attr(not(feature = "postgres"), allow(dead_code))]
    permissions_in_memory: bool,
    /// What Ash Studio answers.
    studio: Option<Router>,
    /// The sections that there is something in. Known when the router is made.
    available: Sections,
    sign_in: Option<String>,
    sign_out: Option<String>,
    max_upload: usize,
}
impl fmt::Debug for Admin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Admin").field("title", &self.title).finish_non_exhaustive()
    }
}
impl Admin {
    /// All public actions of the resources of some domains. An error when two resources have the same name: give
    /// one of them another `name` in its section `api`, see [`ash_api::Expose`].
    pub fn new(domains: impl IntoIterator<Item = Domain>) -> Result<Admin> {
        let domains: Vec<Domain> = domains.into_iter().collect();
        let resources = domains.iter().flat_map(|domain| domain.resources().iter().copied());
        let actions = resources.flat_map(|resource| {
            let public = resource.actions().iter().filter(|action| action.public);
            public.map(move |action| (resource, action.name))
        });
        let api = Api::new(actions)?;
        Ok(Admin {
            api,
            domains,
            title: "Admin".to_owned(),
            allow: None,
            owner: None,
            developers: None,
            people: None,
            defaults: Sections::from([Section::Records, Section::Jobs]),
            permissions_in_memory: false,
            studio: None,
            available: Sections::new(),
            sign_in: None,
            sign_out: None,
            max_upload: uploads::MAX_SIZE,
        })
    }
    /// What the application is called.
    pub fn title(mut self, title: impl Into<String>) -> Admin {
        self.title = title.into();
        self
    }
    /// Who can use the pages. Without this, nobody can.
    ///
    /// It is asked again for each request, in a thread for blocking code, so it can also read something.
    pub fn allow(mut self, allow: impl Fn(&Actor) -> bool + Send + Sync + 'static) -> Admin {
        self.allow = Some(Arc::new(allow));
        self
    }
    /// Who has all sections, and gives them to others on the page "Permissions". Nobody can take anything away from an
    /// owner there, so nobody can lock themselves out.
    ///
    /// They have to be [allowed](Self::allow) as well. Without this, there is no such page, and everybody has the
    /// [default](Self::sections).
    ///
    /// ```
    /// # use ash::prelude::*;
    /// # use ash_admin::{Admin, Section};
    /// # resource! { pub Member, domain: Shop, data_layer: Ets;
    /// #     attributes { uuid_primary_key :id  attribute :name, :string  attribute :role, :atom  attribute :owner, :boolean }
    /// #     actions { defaults [:read] } }
    /// # domain! { pub Shop; resources { resource Member } }
    /// # fn main() -> ash::Result<()> {
    /// let admin = Admin::new([Shop::domain()])?
    ///     .allow(|actor| actor["role"] == atom!("staff").into())
    ///     .owner(|actor| actor["owner"] == true.into())
    ///     .people(Member::query().filter(expr!(role == :staff)))
    ///     .sections([Section::Records]);
    /// # Ok(())
    /// # }
    /// ```
    pub fn owner(mut self, owner: impl Fn(&Actor) -> bool + Send + Sync + 'static) -> Admin {
        self.owner = Some(Arc::new(owner));
        self
    }
    /// Those whom owners can give sections to. They are read without authorization, and only their names are shown.
    ///
    /// An actor has to be a record of the same resource, or a map with its primary key.
    pub fn people(mut self, people: impl Into<Query>) -> Admin {
        self.people = Some(people.into());
        self
    }
    /// What everybody has who was given nothing yet. [`Section::Records`] and [`Section::Jobs`] by default.
    pub fn sections(mut self, sections: impl IntoIterator<Item = Section>) -> Admin {
        self.defaults = sections.into_iter().collect();
        self
    }
    /// Who has [`Section::Developer`] in any case. This is for applications that decide it in their code, since only
    /// owners can give it otherwise.
    pub fn developers(mut self, rule: impl Fn(&Actor) -> bool + Send + Sync + 'static) -> Admin {
        self.developers = Some(Arc::new(rule));
        self
    }
    /// Keeps what owners give in the memory of the process, for development and tests. It is gone when the process
    /// ends. Without the feature `postgres`, this is always so.
    pub fn permissions_in_memory(mut self) -> Admin {
        self.permissions_in_memory = true;
        self
    }
    /// Shows how everything works, in [`Section::Developer`].
    ///
    /// That are rules and private actions, and in debug builds also source code. So nobody sees it but owners, those
    /// whom they give it to, and [`developers`](Self::developers).
    #[cfg(feature = "studio")]
    pub fn studio(mut self, studio: ash_studio::Studio) -> Admin {
        // The prefix is unknown here, and no part of what people read.
        self.studio = Some(studio.interface("", &Offered(&self.api)).data_router());
        self
    }
    /// The sections that there is something in.
    fn available(&self) -> Sections {
        self.available.clone()
    }
    /// What somebody has who was given nothing. Only an owner gives the section for developers.
    fn defaults(&self) -> Sections {
        let mut sections = self.defaults.clone();
        if self.owner.is_none() {
            sections.remove(&Section::Developer);
        }
        sections
    }
    /// The address of the page to sign in, for whoever has not done that yet.
    pub fn sign_in(mut self, address: impl Into<String>) -> Admin {
        self.sign_in = Some(address.into());
        self
    }
    /// The address of a page that signs out.
    pub fn sign_out(mut self, address: impl Into<String>) -> Admin {
        self.sign_out = Some(address.into());
        self
    }
    /// How many bytes a file can have that somebody gives to an action. 20 MB by default. It is in the memory for a
    /// moment. Actions can have smaller limits of their own.
    pub fn max_upload(mut self, bytes: usize) -> Admin {
        self.max_upload = bytes;
        self
    }
    /// The routes, to be nested under a path like `/admin`: the page, its files, and what it asks for under `data`.
    ///
    /// With [`Router::nest_service`], the page is at `/admin` and at `/admin/`. With [`Router::nest`], it is only at the
    /// first one.
    pub fn router(&self) -> Router {
        let mut admin = self.clone();
        let schema = schema::document(&admin);
        let has = |name: &str| schema[name].as_array().is_some_and(|all| !all.is_empty());
        let sections = [
            (Section::Records, has("resources")),
            (Section::Jobs, schema["jobs"] == true),
            (Section::Developer, admin.studio.is_some()),
        ];
        admin.available = sections.into_iter().filter_map(|(one, is)| is.then_some(one)).collect();
        let is_forgetful = cfg!(not(feature = "postgres")) || admin.permissions_in_memory;
        if admin.owner.is_some() && is_forgetful {
            let message = "what owners give to others in the admin pages is only in memory, and gone when the \
                           program ends. Use the feature `postgres` of `ash-admin` to keep it";
            ash::config::log(ash::config::LogLevel::Warn, message);
        }
        let studio = admin.studio.take();
        let plans = jobs::plans(&admin);
        let pages = Arc::new(Pages { admin, schema, plans });
        let limit = DefaultBodyLimit::max(self.max_upload.saturating_add(uploads::ROOM));
        let mut data = Router::new()
            .route("/schema.json", get(read_schema))
            .route("/list", post(list))
            .route("/record", post(record))
            .route("/call", post(call))
            .route("/upload", post(upload).layer(limit))
            .route("/jobs", post(jobs))
            .route("/job", post(job))
            .route("/job/retry", post(retry))
            .route("/job/cancel", post(cancel))
            .route("/schedule/run", post(run_schedule))
            .route("/people", post(people))
            .route("/people/give", post(give));
        if let Some(studio) = studio {
            let guard = from_fn_with_state(pages.clone(), only_developers);
            data = data.nest_service("/studio", studio.layer(guard));
        }
        Router::new()
            .route("/", get(page::index))
            .route("/files/{name}", get(page::file))
            .nest("/data", data)
            .with_state(pages)
    }
}

/// The actions of the pages, for the studio: whoever is allowed can call them here, also when clients can not.
#[cfg(feature = "studio")]
struct Offered<'a>(&'a Api);
#[cfg(feature = "studio")]
impl ash_api::Interface for Offered<'_> {
    fn entries(&self) -> Vec<ash_api::Entry> {
        let of = |exposed: &ash_api::Exposed| {
            let entry = |action: &ash::manifest::Action| ash_api::Entry {
                protocol: ash_api::Protocol::Admin,
                method: "page".to_owned(),
                target: exposed.name.clone(),
                resource: exposed.resource,
                action: action.name,
            };
            exposed.actions.iter().map(entry).collect::<Vec<_>>()
        };
        self.0.resources().iter().flat_map(of).collect()
    }
}

/// What all requests need.
pub(crate) struct Pages {
    pub admin: Admin,
    pub schema: Doc,
    pub plans: Vec<jobs::Plan>,
}
type Asked = State<Arc<Pages>>;

async fn read_schema(State(pages): Asked, extensions: Extensions) -> Response {
    let work = |pages: &Pages, _: RequestScope, access: Access| {
        let mut document = pages.schema.clone();
        if !access.sections.contains(&Section::Records) {
            document["domains"] = json!([]);
            document["resources"] = json!([]);
        }
        document["jobs"] = access.sections.contains(&Section::Jobs).into();
        let names = |all: &Sections| all.iter().map(|one| one.as_str()).collect::<Vec<_>>();
        document["me"] = json!({
            "name": access.actor.name(),
            "sign_out": pages.admin.sign_out,
            "owner": access.is_owner,
            "sections": names(&access.sections),
        });
        if access.is_owner {
            document["sections"] = names(&pages.admin.available).into();
        }
        Ok(document)
    };
    answer(pages, extensions, Need::Entry, work).await
}
/// Makes the handler of a call, with what somebody has to have for it.
macro_rules! handlers {
    ($($name:ident: $need:expr => $work:expr;)*) => {$(
        async fn $name(
            State(pages): Asked, extensions: Extensions, headers: HeaderMap, body: Bytes,
        ) -> Response {
            change(pages, extensions, &headers, &body, $need, $work).await
        }
    )*};
}
const RECORDS: Need = Need::Section(Section::Records);
const JOBS: Need = Need::Section(Section::Jobs);
handlers! {
    list: RECORDS => |pages, scope, _, given| records::list(pages, scope, given);
    record: RECORDS => |pages, scope, _, given| records::record(pages, scope, given);
    call: RECORDS => |pages, scope, _, given| records::call(pages, scope, given);
    jobs: JOBS => |pages, scope, _, given| jobs::list(pages, scope, given);
    job: JOBS => |pages, scope, _, given| jobs::details(pages, scope, given);
    retry: JOBS => |pages, scope, _, given| jobs::retry(pages, scope, given);
    cancel: JOBS => |pages, scope, _, given| jobs::cancel(pages, scope, given);
    run_schedule: JOBS => |pages, scope, _, given| jobs::run_now(pages, scope, given);
    people: Need::Owner => people::list;
    give: Need::Owner => people::give;
}

/// Answers a call. Other sites can make a browser send a form here, with its cookies, but not with this header.
async fn change<T: DeserializeOwned + Send + 'static>(
    pages: Arc<Pages>,
    extensions: Extensions,
    headers: &HeaderMap,
    body: &[u8],
    need: Need,
    work: impl FnOnce(&Pages, RequestScope, Access, T) -> Result<Doc, ClientError> + Send + 'static,
) -> Response {
    if let Err(error) = check_header(headers) {
        return failed(&pages, &error);
    }
    let given: T = match serde_json::from_slice(body) {
        Ok(given) => given,
        Err(error) => {
            let problem = Problem::new("invalid", format!("this can not be read: {error}"));
            return failed(&pages, &ClientError::invalid(problem));
        }
    };
    answer(pages, extensions, need, move |pages, scope, access| work(pages, scope, access, given))
        .await
}
/// The body is only read when somebody may send one.
async fn upload(
    State(pages): Asked,
    extensions: Extensions,
    headers: HeaderMap,
    form: Result<Multipart, MultipartRejection>,
) -> Response {
    let read = async {
        check_header(&headers)?;
        may(&pages, &extensions, RECORDS).await?;
        let form = form.map_err(|_| {
            ClientError::invalid(Problem::new("invalid", "the body has to be multipart/form-data"))
        })?;
        uploads::read(form, pages.admin.max_upload).await
    };
    match read.await {
        Ok(form) => {
            let work = |pages: &Pages, scope, _: Access| uploads::call(pages, scope, form);
            answer(pages, extensions, RECORDS, work).await
        }
        Err(error) => failed(&pages, &error),
    }
}
/// Asks before anything is done, in a thread for blocking code.
async fn may(pages: &Arc<Pages>, extensions: &Extensions, need: Need) -> Result<(), ClientError> {
    let (known, scope) = (pages.clone(), extensions.scope());
    let checked =
        tokio::task::spawn_blocking(move || check(&known.admin, &scope, need).map(|_| ()));
    checked.await.unwrap_or_else(|error| Err(ClientError::internal(error)))
}
/// Around everything that Ash Studio answers.
async fn only_developers(State(pages): Asked, request: Request, next: Next) -> Response {
    let need = Need::Section(Section::Developer);
    match may(&pages, request.extensions(), need).await {
        Ok(()) => next.run(request).await,
        Err(error) => failed(&pages, &error),
    }
}
fn check_header(headers: &HeaderMap) -> Result<(), ClientError> {
    if headers.get("x-ash-admin").is_some_and(|value| value == "1") {
        return Ok(());
    }
    let problem = Problem::new("missing_header", "the header `x-ash-admin: 1` is missing");
    Err(ClientError::new(Status::Forbidden, problem))
}
async fn answer(
    pages: Arc<Pages>,
    extensions: Extensions,
    need: Need,
    work: impl FnOnce(&Pages, RequestScope, Access) -> Result<Doc, ClientError> + Send + 'static,
) -> Response {
    let known = pages.clone();
    let done = tokio::task::spawn_blocking(move || {
        let scope = extensions.scope();
        let access = check(&known.admin, &scope, need)?;
        work(&known, scope, access)
    });
    match done.await.unwrap_or_else(|error| Err(ClientError::internal(error))) {
        Ok(document) => ([(header::CACHE_CONTROL, "no-store")], Json(document)).into_response(),
        Err(error) => failed(&pages, &error),
    }
}
fn failed(pages: &Pages, error: &ClientError) -> Response {
    let mut document = error.to_json();
    if error.status == Status::Unauthenticated {
        document["sign_in"] = pages.admin.sign_in.as_deref().into();
        document["title"] = pages.admin.title.as_str().into();
    }
    let status = StatusCode::from_u16(error.status.http_code());
    let status = status.unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response =
        (status, [(header::CACHE_CONTROL, "no-store")], Json(document)).into_response();
    if let Some(seconds) = error.retry_after {
        response.headers_mut().insert(header::RETRY_AFTER, seconds.into());
    }
    response
}

/// Runs the example of the guide.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/admin.md")]
struct Guide;
