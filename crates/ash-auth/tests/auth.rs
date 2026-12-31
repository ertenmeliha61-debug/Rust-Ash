//! Signing in through the routes, and above all, what does not work.

use ash::http::RequestExt;
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash_api::{Api, Call, Expose, Reply};
use ash_auth::{ApiKeys, Auth, AuthRoutes, Identities, Settings};
use ash_remote::{Answer, Remote};
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::{Method, StatusCode, header::HeaderMap};
use axum::middleware::{Next, from_fn};
use axum::{Json as JsonAnswer, Router, routing::get};
use serde_json::{Value as Json, json};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, Once};
use tower::ServiceExt;

static MAILS: Mutex<Option<Sender<(String, String)>>> = Mutex::new(None);

resource! {
    pub User, domain: Accounts, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Auth, Expose], notifiers: [Listener];
    api { actions [:read, :register_with_password, :sign_in_with_password, :change_password] }
    auth {
        password identity: :email, accept: [:name]
        reset mail: ash_auth::mail(|user, token| {
            let mail = (user.value("email").to_string(), token.to_owned());
            MAILS.lock().unwrap().as_ref().unwrap().send(mail).map_err(AshError::from_std)
        })
        oauth :google, client_id: "TEST_ID", client_secret: "TEST_SECRET", fields: [name: "name"]
        oauth :github, client_id: "TEST_ID", client_secret: "TEST_SECRET", fields: [name: "login"]
    }
    attributes {
        uuid_primary_key :id
        attribute :email, :ci_string, public?: true, allow_nil?: false
        attribute :name, :string, public?: true
        attribute :note, :string, default: "only for us"
    }
    identities { identity :unique_email, [:email], pre_check_with: Accounts }
    actions { defaults [:read] }
    policies { policy action_type(:read) { authorize_if expr(id == ^actor(:id)) } }
}
resource! { pub ApiKey, domain: Accounts, data_layer: Ets, extensions: [ApiKeys, Expose]; api { actions [:mine, :issue, :revoke] } }
resource! { pub Identity, domain: Accounts, data_layer: Ets, extensions: [Identities]; }
domain! { pub Accounts; resources { resource User  resource ApiKey  resource Identity } }

/// With Redis when there is one, and otherwise in memory.
fn use_store() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let Ok(url) = std::env::var("ASH_REDIS_URL") else {
            return eprintln!("without Redis, because ASH_REDIS_URL is not set");
        };
        ash_store::set(ash_redis::Redis::connect(&url).unwrap());
        for prefix in ["auth:", "limits:count:auth:"] {
            ash_store::get().remove_all(prefix).unwrap();
        }
    });
}

fn app() -> Router {
    use_store();
    let settings = Settings::new()
        .address("https://shop.example/auth")
        .secret("TEST_ID", "client")
        .secret("TEST_SECRET", "hush");
    let auth = AuthRoutes::new([Accounts::domain()], settings).unwrap();
    assert_eq!(auth.cookie_name(), "__Host-session");
    let who = |request: Request| async move {
        let actor = request.actor().cloned().unwrap_or_default();
        assert!(!format!("{actor:?} {}", actor.to_json()).contains("argon2"));
        JsonAnswer(json!({ "email": actor.field("email").to_json() }))
    };
    let address = |mut request: Request, next: Next| async move {
        let client = request.headers().get("test-ip").map(|ip| ip.to_str().unwrap().to_owned());
        if let Some(client) = client {
            request.share("client_ip", client);
        }
        next.run(request).await
    };
    Router::new()
        .route("/who", get(who))
        .nest("/auth", auth.router())
        .layer(auth.layer())
        .layer(from_fn(address))
}

struct Answered {
    status: StatusCode,
    headers: HeaderMap,
    body: Json,
}
impl Answered {
    /// `name=value` of a cookie that was set.
    fn cookie(&self, name: &str) -> String {
        let mut cookies =
            self.headers.get_all("set-cookie").iter().map(|cookie| cookie.to_str().unwrap());
        let cookie = cookies.rfind(|cookie| cookie.starts_with(name)).unwrap();
        assert!(cookie.ends_with("; HttpOnly; SameSite=Lax; Secure"), "{cookie}");
        cookie.split(';').next().unwrap().to_owned()
    }
    fn session(&self) -> String {
        self.cookie("__Host-session=")
    }
    fn location(&self) -> &str {
        self.headers["location"].to_str().unwrap()
    }
}
async fn send(
    app: &Router,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: Json,
) -> Answered {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let body = match body {
        Json::Null => Body::empty(),
        body => {
            request = request.header("content-type", "application/json");
            Body::from(body.to_string())
        }
    };
    let response = app.clone().oneshot(request.body(body).unwrap()).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(
        !text.contains("argon2") && !text.contains("hashed") && !text.contains("only for us"),
        "{text}"
    );
    let body = serde_json::from_str(&text).unwrap_or_default();
    Answered { status: parts.status, headers: parts.headers, body }
}
async fn post(app: &Router, path: &str, body: Json) -> Answered {
    send(app, Method::POST, path, &[], body).await
}
async fn who(app: &Router, headers: &[(&str, &str)]) -> Answered {
    send(app, Method::GET, "/who", headers, Json::Null).await
}

#[test]
fn definitions_are_valid() {
    Accounts::domain().verify().unwrap();
    Api::of([Accounts::domain()]).unwrap();
    for resource in Accounts::domain().resources() {
        assert!(resource.verification().warnings.is_empty(), "{:?}", resource.verification());
    }
    let languages = ["ko", "ja", "en", "zh-TW", "zh-CN"];
    let user = User::resource();
    let hash = user.attribute("hashed_password").unwrap();
    assert!(hash.sensitive && !hash.public);
    for name in [
        "register_with_password",
        "sign_in_with_password",
        "change_password",
        "sign_in_with_google",
    ] {
        let action = user.action(name).unwrap();
        assert!(languages.iter().all(|language| action.labels.get(language).is_some()));
        let features =
            user.extensions().iter().flat_map(|e| e.describe_action(user, action).features).count();
        assert!(features > 0, "{name}");
    }
    assert!(!user.action("sign_in_with_google").unwrap().public);
}

/// Hears of every change, like a log or an audit would.
struct Listener;
impl Notifier for Listener {
    fn notify(&self, notification: &Notification) {
        let changeset = notification.changeset.as_ref().unwrap();
        let seen = format!("{changeset:?} {:?} {:?}", changeset.params, changeset.arguments);
        assert!(!seen.contains("correct horse"), "{seen}");
    }
}

#[test]
fn secrets_are_not_in_errors() {
    let input = map! { email: "zoe@example.com", password: "seven77" };
    let error = ash::create_input(
        User,
        input,
        opts! { action: "register_with_password", authorize: false },
    );
    let error = error.unwrap_err();
    assert!(!format!("{error} {error:?}").contains("seven77"), "{error:?}");
    let input = map! { email: "zoe@example.com", password: "seven777" };
    let input =
        ActionInput::for_action(User, "sign_in_with_password", input, opts! { authorize: false });
    assert!(!format!("{input:?}").contains("seven777"), "{input:?}");
    let error = ash::run_action(input, opts! { authorize: false }).unwrap_err();
    assert!(!format!("{error} {error:?}").contains("seven777"), "{error:?}");
}

#[tokio::test]
async fn sign_in_and_out() {
    let app = app();
    let ada = json!({"email": "ada@example.com", "password": "correct horse", "name": "Ada"});
    let registered = post(&app, "/auth/register", ada.clone()).await;
    assert_eq!(registered.status, StatusCode::CREATED);
    assert_eq!(registered.body["user"]["email"], "ada@example.com");
    assert_eq!(registered.body["user"]["name"], "Ada");
    assert_eq!(
        who(&app, &[("cookie", &registered.session())]).await.body["email"],
        "ada@example.com"
    );
    let short =
        post(&app, "/auth/register", json!({"email": "x@example.com", "password": "short"})).await;
    assert_eq!(
        (short.status, &short.body["errors"][0]["field"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("password"))
    );

    let ada = json!({"email": "ADA@example.com", "password": "correct horse"});
    let signed_in = post(&app, "/auth/sign-in", ada).await;
    assert_eq!(signed_in.status, StatusCode::OK);
    let session = signed_in.session();
    assert_ne!(session, registered.session());
    let me = send(&app, Method::GET, "/auth/me", &[("cookie", &session)], Json::Null).await;
    assert_eq!(me.body["user"]["name"], "Ada");
    assert_eq!(me.headers["cache-control"], "no-store");

    // Both sessions work, until one of them signs out, and then the other one everywhere.
    let out = send(&app, Method::POST, "/auth/sign-out", &[("cookie", &session)], Json::Null).await;
    assert_eq!((out.status, out.session()), (StatusCode::NO_CONTENT, "__Host-session=".to_owned()));
    assert_eq!(who(&app, &[("cookie", &session)]).await.body["email"], Json::Null);
    let other = registered.session();
    assert_eq!(who(&app, &[("cookie", &other)]).await.body["email"], "ada@example.com");
    send(&app, Method::POST, "/auth/sign-out-everywhere", &[("cookie", &other)], Json::Null).await;
    let me = send(&app, Method::GET, "/auth/me", &[("cookie", &other)], Json::Null).await;
    assert_eq!(
        (me.status, &me.body["errors"][0]["code"]),
        (StatusCode::UNAUTHORIZED, &json!("unauthenticated"))
    );
}

#[tokio::test]
async fn nobody_finds_out_who_has_an_account() {
    let app = app();
    post(&app, "/auth/register", json!({"email": "bob@example.com", "password": "correct horse"}))
        .await;
    let wrong =
        post(&app, "/auth/sign-in", json!({"email": "bob@example.com", "password": "wrong horse"}))
            .await;
    let unknown =
        post(&app, "/auth/sign-in", json!({"email": "eve@example.com", "password": "wrong horse"}))
            .await;
    assert_eq!((wrong.status, &wrong.body), (unknown.status, &unknown.body));
    assert_eq!(
        (wrong.status, &wrong.body["errors"][0]["code"]),
        (StatusCode::UNAUTHORIZED, &json!("wrong_credentials"))
    );

    // Too many tries from one address on the network do not lock out others.
    let given = json!({"email": "bob@example.com", "password": "wrong horse"});
    let here = [("test-ip", "203.0.113.7")];
    let mut last = StatusCode::OK;
    for _ in 0..11 {
        last = send(&app, Method::POST, "/auth/sign-in", &here, given.clone()).await.status;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    let right = json!({"email": "bob@example.com", "password": "correct horse"});
    let refused = send(&app, Method::POST, "/auth/sign-in", &here, right.clone()).await;
    assert!(
        refused.status == StatusCode::TOO_MANY_REQUESTS
            && refused.headers.contains_key("retry-after")
    );
    let there = [("test-ip", "203.0.113.8")];
    assert_eq!(
        send(&app, Method::POST, "/auth/sign-in", &there, right).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn another_password_ends_sessions() {
    let app = app();
    let (sender, mails): (_, Receiver<(String, String)>) = channel();
    *MAILS.lock().unwrap() = Some(sender);
    let cy = |password: &str| json!({"email": "cy@example.com", "password": password});
    let here = post(&app, "/auth/register", cy("correct horse")).await.session();
    let there = post(&app, "/auth/sign-in", cy("correct horse")).await.session();
    let change = |current: &str| json!({"current_password": current, "password": "battery staple"});
    let path = "/auth/password/change";
    let wrong = send(&app, Method::POST, path, &[("cookie", &here)], change("wrong horse")).await;
    assert_eq!(wrong.body["errors"][0]["field"], "current_password");
    let changed =
        send(&app, Method::POST, path, &[("cookie", &here)], change("correct horse")).await;
    assert_eq!(changed.status, StatusCode::NO_CONTENT);
    assert_eq!(who(&app, &[("cookie", &here)]).await.body["email"], "cy@example.com");
    assert_eq!(who(&app, &[("cookie", &there)]).await.body["email"], Json::Null);
    assert_eq!(
        post(&app, "/auth/sign-in", cy("correct horse")).await.status,
        StatusCode::UNAUTHORIZED
    );

    // With a mail. An address without an account looks the same.
    let unknown = post(&app, "/auth/password/forgot", json!({"email": "nobody@example.com"})).await;
    let known = post(&app, "/auth/password/forgot", json!({"email": "cy@example.com"})).await;
    assert_eq!((known.status, unknown.status), (StatusCode::ACCEPTED, StatusCode::ACCEPTED));
    let mail =
        tokio::task::spawn_blocking(move || mails.recv_timeout(std::time::Duration::from_secs(10)));
    let (to, token) = mail.await.unwrap().unwrap();
    assert_eq!(to, "cy@example.com");
    let reset = json!({"token": token, "password": "a third one"});
    assert_eq!(
        post(&app, "/auth/password/reset", reset.clone()).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(post(&app, "/auth/password/reset", reset).await.body["errors"][0]["field"], "token");
    assert_eq!(who(&app, &[("cookie", &here)]).await.body["email"], Json::Null);
    assert_eq!(post(&app, "/auth/sign-in", cy("a third one")).await.status, StatusCode::OK);
}

#[tokio::test]
async fn tokens_and_keys() {
    let app = app();
    let dan = json!({"email": "dan@example.com", "password": "correct horse"});
    post(&app, "/auth/register", dan.clone()).await;
    let tokens = post(&app, "/auth/token", dan).await.body;
    let bearer = |token: &Json| format!("Bearer {}", token.as_str().unwrap());
    let access = bearer(&tokens["access_token"]);
    assert_eq!(who(&app, &[("authorization", &access)]).await.body["email"], "dan@example.com");
    let refresh = json!({"refresh_token": tokens["refresh_token"]});
    let newer = post(&app, "/auth/token/refresh", refresh.clone()).await;
    assert_eq!(newer.status, StatusCode::OK);
    let access = bearer(&newer.body["access_token"]);
    assert_eq!(who(&app, &[("authorization", &access)]).await.status, StatusCode::OK);
    // Somebody has a copy of the refresh token: everything that came from it ends.
    assert_eq!(post(&app, "/auth/token/refresh", refresh).await.status, StatusCode::UNAUTHORIZED);
    let refused = who(&app, &[("authorization", &access)]).await;
    assert_eq!(
        (refused.status, &refused.body["errors"][0]["code"]),
        (StatusCode::UNAUTHORIZED, &json!("invalid_token"))
    );

    let user = ash::read_one(
        Query::new(User).filter(kw! { email: "dan@example.com" }),
        opts! { authorize: false },
    );
    let user = user.unwrap().unwrap();
    let issue = |opts: Opts| {
        ash::run_action(
            ActionInput::for_action(ApiKey, "issue", map! { name: "Backup" }, opts.clone()),
            opts,
        )
    };
    assert!(issue(Opts::new()).is_err());
    let issued = issue(opts! { actor: &user }).unwrap();
    let key = issued.field("key").to_string();
    assert_eq!(who(&app, &[("x-api-key", &key)]).await.body["email"], "dan@example.com");
    assert_eq!(
        who(&app, &[("authorization", &format!("Bearer {key}"))]).await.status,
        StatusCode::OK
    );
    let mut call = Call::new(ApiKey, "issue");
    call.input.insert("name".into(), "Phone".into());
    call.scope.actor = Some((&user).into());
    let Reply::Value(shown) = Api::of([Accounts::domain()]).unwrap().call(call).await.unwrap()
    else {
        panic!("it is a value");
    };
    assert!(shown["key"].as_str().unwrap().starts_with("ak_") && shown["name"] == "Phone");
    let id = shown["id"].as_str().unwrap();
    let phone = ash::get(ApiKey, id, opts! { actor: &user }).unwrap();
    let revoke = Changeset::for_destroy(&phone, "revoke", (), opts! { actor: &user });
    ash::destroy(revoke, opts! { actor: &user }).unwrap();
    let mine = ash::read(ApiKey, opts! { actor: &user }).unwrap().into_records();
    assert!(mine.len() == 1 && !mine[0].value("last_used_at").is_nil());
    assert!(!format!("{:?}", mine[0]).contains(&key));
    assert!(ash::read(ApiKey, ()).unwrap().into_records().is_empty());
    let stranger = opts! { actor: map! { id: 1 } };
    assert!(
        ash::destroy(Changeset::for_destroy(&mine[0], "revoke", (), stranger.clone()), stranger)
            .is_err()
    );
    let own = opts! { actor: &user };
    ash::destroy(Changeset::for_destroy(&mine[0], "revoke", (), own.clone()), own).unwrap();
    assert_eq!(who(&app, &[("x-api-key", &key)]).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn old_hashes_are_renewed() {
    use argon2::password_hash::{PasswordHasher, SaltString};
    let app = app();
    let ivy = json!({"email": "ivy@example.com", "password": "correct horse"});
    let session = post(&app, "/auth/register", ivy.clone()).await.session();
    let system = || opts! { authorize: false };
    let find =
        move || ash::read_one(Query::new(User).filter(kw! { email: "ivy@example.com" }), system());
    let user = find().unwrap().unwrap();
    let hash = user.value("hashed_password").to_string();
    let salt = SaltString::from_b64(hash.split('$').nth(4).unwrap()).unwrap();
    let params = argon2::Params::new(64, 1, 1, None).unwrap();
    let weak = argon2::Argon2::new(Default::default(), Default::default(), params);
    let weak = weak.hash_password(b"correct horse", &salt).unwrap().to_string();
    let changeset = Changeset::for_update(&user, "store_password_hash", (), system());
    ash::update(changeset.force_change_attribute("hashed_password", weak), system()).unwrap();
    assert_eq!(post(&app, "/auth/sign-in", ivy).await.status, StatusCode::OK);
    assert_eq!(find().unwrap().unwrap().value("hashed_password").to_string(), hash);
    assert_eq!(who(&app, &[("cookie", &session)]).await.body["email"], "ivy@example.com");
}

/// Goes to the other service and comes back. Returns the answer of the last step.
async fn sign_in_with(app: &Router, service: &str, change_state: bool) -> Answered {
    let path = format!("/auth/oauth/{service}?return_to=/orders");
    let start = send(app, Method::GET, &path, &[], Json::Null).await;
    assert_eq!(start.status, StatusCode::SEE_OTHER);
    let location = start.location().to_owned();
    assert!(location.contains("code_challenge_method=S256") && !location.contains("hush"));
    let state = location.split("&state=").nth(1).unwrap().split('&').next().unwrap();
    let state = if change_state { "made-up" } else { state };
    let path = format!("/auth/oauth/{service}/callback?code=abc&state={state}");
    send(app, Method::GET, &path, &[("cookie", &start.cookie("__Host-oauth="))], Json::Null).await
}

#[tokio::test]
async fn sign_in_with_others() {
    let app = app();
    let _google = Remote::fake("auth_google", |asked| {
        match asked.path() {
        "/token" => {
            let body = String::from_utf8(asked.body.clone()).unwrap();
            assert!(body.contains("code=abc") && body.contains("code_verifier=") && body.contains("client_secret=hush"));
            Answer::new(200).with_json(&json!({"access_token": "t"}))
        }
        _ => Answer::new(200).with_json(
            &json!({"sub": "42", "email": "Fay@example.com", "email_verified": true, "name": "Fay"}),
        ),
    }
    });
    let _github = Remote::fake("auth_github", |asked| match asked.path() {
        "/login/oauth/access_token" => Answer::new(200).with_json(&json!({"access_token": "t"})),
        "/user" => Answer::new(200)
            .with_json(&json!({"id": 7, "login": "mallory", "email": "gus@example.com"})),
        _ => Answer::new(200)
            .with_json(&json!([{"email": "gus@example.com", "primary": true, "verified": false}])),
    });

    let refused = sign_in_with(&app, "google", true).await;
    assert_eq!(
        (refused.status, &refused.body["errors"][0]["code"]),
        (StatusCode::FORBIDDEN, &json!("invalid_state"))
    );
    // The state alone is not enough: the browser has to be the one that has started it.
    let start = send(&app, Method::GET, "/auth/oauth/google", &[], Json::Null).await;
    let state = start.location().split("&state=").nth(1).unwrap().split('&').next().unwrap();
    let path = format!("/auth/oauth/google/callback?code=abc&state={state}");
    assert_eq!(send(&app, Method::GET, &path, &[], Json::Null).await.status, StatusCode::FORBIDDEN);

    // Somebody has registered with the address of Fay before.
    let squatter = json!({"email": "fay@example.com", "password": "correct horse"});
    let session = post(&app, "/auth/register", squatter.clone()).await.session();
    let fay = sign_in_with(&app, "google", false).await;
    assert_eq!((fay.status, fay.location()), (StatusCode::SEE_OTHER, "/orders"));
    assert_eq!(who(&app, &[("cookie", &fay.session())]).await.body["email"], "fay@example.com");
    assert_eq!(who(&app, &[("cookie", &session)]).await.body["email"], Json::Null);
    assert_eq!(post(&app, "/auth/sign-in", squatter).await.status, StatusCode::UNAUTHORIZED);
    // The second time, it is the same user.
    sign_in_with(&app, "google", false).await;
    let count = ash::count(
        Query::new(User).filter(kw! { email: "fay@example.com" }),
        opts! { authorize: false },
    );
    assert_eq!(count.unwrap(), 1);

    // An address that is not verified does not open the account that it belongs to.
    let gus = json!({"email": "gus@example.com", "password": "correct horse"});
    post(&app, "/auth/register", gus.clone()).await;
    let refused = sign_in_with(&app, "github", false).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        !refused
            .headers
            .get_all("set-cookie")
            .iter()
            .any(|c| c.to_str().unwrap().starts_with("__Host-session"))
    );
    assert_eq!(post(&app, "/auth/sign-in", gus).await.status, StatusCode::OK);
}

/// The same with a real database, which only reads the hash when somebody asks for it.
mod with_postgres {
    use super::*;
    use ash_postgres::{CreateTable, Postgres, Repo};

    resource! {
        pub Member, domain: Club, data_layer: Postgres, extensions: [Auth];
        auth { password identity: :email  read_action :active }
        postgres { table "auth_members" }
        attributes {
            uuid_primary_key :id
            attribute :email, :ci_string, public?: true, allow_nil?: false
            attribute :banned, :boolean, allow_nil?: false, default: false
        }
        identities { identity :unique_email, [:email] }
        actions {
            defaults [:read]
            read :active { filter expr(banned == false) }
            update :ban { accept []  change set_attribute(:banned, true) }
        }
    }
    resource! { pub MemberKey, domain: Club, data_layer: Postgres, extensions: [ApiKeys]; postgres { table "auth_keys" } }
    domain! { pub Club; resources { resource Member  resource MemberKey } }

    #[tokio::test]
    async fn members() {
        let Ok(url) = std::env::var("ASH_POSTGRES_URL") else {
            return eprintln!("skipped, because ASH_POSTGRES_URL is not set");
        };
        let prepare = move || {
            Repo::connect(&url).unwrap().start();
            for table in [Member::resource(), MemberKey::resource()] {
                Postgres::drop_table(table).unwrap();
                CreateTable::new(table).run().unwrap();
            }
            AuthRoutes::new([Club::domain()], Settings::new().development()).unwrap()
        };
        use_store();
        let auth = tokio::task::spawn_blocking(prepare).await.unwrap();
        let app = Router::new().nest("/auth", auth.router()).layer(auth.layer());
        let given = json!({"email": "hal@example.com", "password": "correct horse"});
        let registered = post(&app, "/auth/register", given.clone()).await;
        assert_eq!(registered.status, StatusCode::CREATED);
        assert_eq!(
            post(&app, "/auth/register", given.clone()).await.status,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(post(&app, "/auth/sign-in", given).await.status, StatusCode::OK);
        let change = json!({"current_password": "correct horse", "password": "battery staple"});
        let cookie = registered.headers["set-cookie"].to_str().unwrap().split(';').next().unwrap();
        let headers = [("cookie", cookie)];
        let changed = send(&app, Method::POST, "/auth/password/change", &headers, change).await;
        assert_eq!(changed.status, StatusCode::NO_CONTENT);
        assert_eq!(
            send(&app, Method::GET, "/auth/me", &headers, Json::Null).await.status,
            StatusCode::OK
        );

        let keys = move || {
            let member = ash::read_one(Member, ()).unwrap().unwrap();
            assert!(!format!("{} {:?}", member.to_json(), member.fields).contains("argon2"));
            let opts = opts! { actor: &member };
            let issue =
                ActionInput::for_action(MemberKey, "issue", map! { name: "Backup" }, opts.clone());
            ash::run_action(issue, opts).unwrap().field("key").to_string()
        };
        let key = tokio::task::spawn_blocking(keys).await.unwrap();
        let headers = [("x-api-key", key.as_str())];
        assert_eq!(
            send(&app, Method::GET, "/auth/me", &headers, Json::Null).await.status,
            StatusCode::OK
        );

        // Whoever `read_action` does not find is out with the next request.
        let ban = || {
            let member = ash::read_one(Member, ()).unwrap().unwrap();
            ash::update(Changeset::for_update(&member, "ban", (), ()), ()).unwrap();
        };
        tokio::task::spawn_blocking(ban).await.unwrap();
        for headers in [headers, [("cookie", cookie)]] {
            let me = send(&app, Method::GET, "/auth/me", &headers, Json::Null).await;
            assert_eq!(me.status, StatusCode::UNAUTHORIZED);
        }
        let given = json!({"email": "hal@example.com", "password": "battery staple"});
        assert_eq!(post(&app, "/auth/sign-in", given).await.status, StatusCode::UNAUTHORIZED);
    }
}
