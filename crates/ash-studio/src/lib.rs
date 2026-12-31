//! Ash Studio: a page that shows how each action of a backend works.
//!
//! For every action it has the ways to call it, its input, and what happens then, step by step: what is
//! checked and changed, which policies decide, what is written, and who hears of it. All of that comes from
//! the definitions of the resources, so it is never out of date. What extensions do, such as caches, limits and
//! schedules, they say themselves, see [`ash::describe`].
//!
//! **This shows private logic**: policies, internal actions and, in debug builds, source code. Nobody else
//! has to see that, so only mount it in development.
//!
//! ```no_run
//! use ash::prelude::*;
//! use ash_api::{Api, Expose};
//! use ash_rest::Rest;
//! use ash_studio::Studio;
//! use axum::Router;
//!
//! resource! {
//!     /// Somebody asks for help.
//!     pub Ticket, domain: Support, data_layer: Ets, extensions: [Expose];
//!     api { actions [:read, :open]  name "tickets" }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :subject, :string, public?: true, allow_nil?: false
//!     }
//!     actions { defaults [:read]  create :open { accept [:subject] } }
//! }
//! domain! { pub Support; resources { resource Ticket } }
//!
//! # fn main() -> ash::Result<()> {
//! let api = Api::of([Support::domain()])?;
//! let rest = Rest::new(api.clone());
//! let mut app = Router::new().nest("/api", rest.router());
//! if cfg!(debug_assertions) {
//!     let studio = Studio::new(api).title("Support").interface("/api", &rest);
//!     // Open http://localhost:3000/studio
//!     app = app.nest_service("/studio", studio.router());
//! }
//! # let _: Router = app;
//! # Ok(())
//! # }
//! ```

mod actions;
mod blueprint;
mod features;
mod known;
mod logic;
mod phrases;
mod policies;
mod reactors;
mod recorded;
mod resources;
mod runs;
mod signals;
mod stages;
mod text;
mod titles;
mod typescript;
mod unseen;

use ash::Domain;
use ash::writes::{self, Recorded};
use ash_api::{Api, Interface};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use blueprint::{App, Blueprint};
use known::Known;
use logic::Limits;
use std::sync::Arc;
pub use unseen::add_check;

/// Made by `npm run build` in `web`.
const PAGE: &str = include_str!("../assets/index.html");

/// Describes a backend, and serves the page that shows it. See the [crate](self).
#[derive(Clone)]
pub struct Studio {
    api: Api,
    title: String,
    version: Option<String>,
    domains: Vec<Domain>,
    entries: Vec<(String, ash_api::Entry)>,
    limits: Limits,
    recorded: Option<Arc<Recorded>>,
    by_database: Vec<String>,
}
impl Studio {
    /// Shows the resources of an [`Api`], and all others in their domains.
    pub fn new(api: Api) -> Studio {
        let title = "Backend".to_owned();
        let limits = Limits::default();
        Studio {
            api,
            title,
            version: None,
            domains: vec![],
            entries: vec![],
            limits,
            recorded: None,
            by_database: vec![],
        }
    }
    /// What the backend is called.
    pub fn title(mut self, title: impl Into<String>) -> Studio {
        self.title = title.into();
        self
    }
    /// The version of the backend.
    pub fn version(mut self, version: impl Into<String>) -> Studio {
        self.version = Some(version.into());
        self
    }
    /// More domains, which clients do not see.
    pub fn domains(mut self, domains: impl IntoIterator<Item = Domain>) -> Studio {
        self.domains.extend(domains);
        self
    }
    /// An interface, and the path where its router is nested.
    pub fn interface(mut self, path: &str, interface: &impl Interface) -> Studio {
        let entries = interface.entries().into_iter();
        self.entries.extend(entries.map(|entry| (path.to_owned(), entry)));
        self
    }
    /// How much of the logic in functions is shown: how many calls away from the action, and how many lines for each step with
    /// all that it calls. Without this, it is 12 and 400. Where one of them ends, the page says that there is more.
    pub fn limits(mut self, depth: usize, nodes: usize) -> Studio {
        self.limits = Limits { depth, nodes };
        self
    }
    /// Compares what the page shows with what actions have written while they were [recorded](ash::writes::Recorder). What is
    /// not shown is added to the page of the action, and to what [`findings`](Self::findings) returns.
    ///
    /// Without this, a debug build takes what is in the folder of the environment variable `ASH_RECORD_WRITES`. That is what
    /// `cargo ash test` does with all tests.
    pub fn recorded(mut self, recorded: Recorded) -> Studio {
        self.recorded = Some(Arc::new(recorded));
        self
    }
    /// Tables that the database writes itself, for example with a trigger. The code of the application can not say so, so
    /// they are left out of the comparison with what was [recorded](Self::recorded), when the statement does not name them.
    pub fn database_writes(
        mut self,
        tables: impl IntoIterator<Item = impl Into<String>>,
    ) -> Studio {
        self.by_database.extend(tables.into_iter().map(Into::into));
        self
    }
    fn recording(&self) -> Option<Arc<Recorded>> {
        if self.recorded.is_some() {
            return self.recorded.clone();
        }
        let folder = std::env::var_os(writes::FOLDER).filter(|folder| !folder.is_empty())?;
        cfg!(debug_assertions).then(|| Recorded::read(folder).unwrap_or_default().into())
    }

    /// The document that the page shows. It needs no server, so a program can also write it to a file.
    pub fn blueprint(&self) -> serde_json::Value {
        serde_json::to_value(self.document()).expect("it only has texts, numbers and lists")
    }
    /// Code can be nested deeply, and the threads of a server have a small stack. So this has a thread of its own.
    fn document(&self) -> Blueprint {
        /// The system only gives as much of it as is used.
        const STACK: usize = 256 << 20;
        std::thread::scope(|scope| {
            let builder =
                std::thread::Builder::new().name("ash-studio".to_owned()).stack_size(STACK);
            match builder.spawn_scoped(scope, || self.describe()) {
                Ok(thread) => {
                    thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                }
                Err(_) => self.describe(),
            }
        })
    }
    fn describe(&self) -> Blueprint {
        let known = Known::new(&self.api, &self.domains, &self.entries, self.limits);
        let actions = actions::all(&known);
        let signals = known.signals.iter().map(|entry| signals::signal(&known, entry)).collect();
        let resources = known.resources.iter().map(|r| resources::resource(&known, *r)).collect();
        let domains = known.domains.iter().map(resources::domain).collect();
        let mut document = Blueprint {
            format: 1,
            app: App {
                name: self.title.clone(),
                version: self.version.clone(),
                revision: String::new(),
            },
            domains,
            resources,
            actions,
            reactors: known.reactors.take().into_values().flatten().collect(),
            signals,
            problems: resources::problems(&known),
        };
        if let Some(recorded) = self.recording() {
            recorded::add_to(&mut document, &known, &recorded, &self.by_database);
        }
        unseen::add_to(&mut document);
        let text = serde_json::to_string(&document).expect("it only has texts, numbers and lists");
        document.app.revision = format!("{:016x}", hash(&text));
        document
    }
    /// TypeScript types of what clients send and get, with the names of all fields in all languages. For people and
    /// for AI models that write a client.
    pub fn typescript(&self) -> String {
        typescript::file(&self.api)
    }
    /// The routes, to be nested under a path like `/studio`: the page, and those of
    /// [`data_router`](Self::data_router).
    ///
    /// Everybody who can reach them sees how the backend works, so leave them out in production.
    ///
    /// With [`Router::nest_service`], the page is at `/studio` and at `/studio/`. With [`Router::nest`], it is
    /// only at the first one.
    pub fn router(&self) -> Router {
        self.data_router().route("/", get(page))
    }
    /// Only what the page asks for, for another page that shows it in its own way: `/blueprint.json`, `/types.ts` with
    /// [`typescript`](Self::typescript), and `/runs.json` with what a job queue says about its runs.
    ///
    /// Everybody who can reach them sees how the backend works. Let the page around it decide who that is.
    pub fn data_router(&self) -> Router {
        let blueprint = self.blueprint();
        let revision = blueprint["app"]["revision"].as_str().unwrap_or_default();
        let tag: Arc<str> = format!("\"{revision}\"").into();
        let document: Arc<str> = blueprint.to_string().into();
        let answer = async move |headers: HeaderMap| document_response(&headers, &tag, &document);
        let types: Arc<str> = self.typescript().into();
        let types = async move || {
            // Not as TypeScript, which browsers take for a video.
            let headers = [
                (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
            ];
            (headers, types.to_string())
        };
        let router = Router::new().route("/blueprint.json", get(answer));
        router.route("/types.ts", get(types)).route("/runs.json", get(runs_response))
    }
}

async fn page() -> impl IntoResponse {
    ([(header::CACHE_CONTROL, "no-cache")], Html(PAGE))
}
async fn runs_response() -> Response {
    // Whoever knows about the runs may have to ask a database.
    match tokio::task::spawn_blocking(runs::report).await {
        Ok(report) => ([(header::CACHE_CONTROL, "no-store")], Json(report)).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
fn document_response(headers: &HeaderMap, tag: &str, document: &str) -> Response {
    let known = headers.get_all(header::IF_NONE_MATCH).iter().filter_map(|tag| tag.to_str().ok());
    let mut known = known.flat_map(|tags| tags.split(','));
    let own = [(header::ETAG, tag.to_owned()), (header::CACHE_CONTROL, "no-cache".to_owned())];
    // Proxies that compress make a weak tag of it.
    if known
        .any(|other| matches!(other.trim(), "*") || other.trim().trim_start_matches("W/") == tag)
    {
        return (StatusCode::NOT_MODIFIED, own).into_response();
    }
    (own, [(header::CONTENT_TYPE, "application/json")], document.to_owned()).into_response()
}
/// FNV-1a, which is the same in every process, other than the hashes of the standard library.
fn hash(text: &str) -> u64 {
    let start = 0xcbf2_9ce4_8422_2325;
    text.bytes().fold(start, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}
