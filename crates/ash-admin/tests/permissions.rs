//! Who has which section, and who decides that. In a process of its own, because of the database at the end.

use ash::http::RequestExt;
use ash::prelude::*;
use ash_admin::{Admin, Section};
use ash_jobs::Jobs;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value as Json, json};
use tower::ServiceExt;

resource! {
    pub Member, domain: Office, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Jobs];
    jobs { schedule :tidy, cron: "0 3 * * *" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false
        attribute :email, :string, public?: true, sensitive?: true
        attribute :role, :string, public?: true
        attribute :owner, :boolean, default: false
    }
    actions { defaults [:read, create: [:name, :email, :role, :owner]]  action :tidy { run |_, _| Ok(()) } }
    // Nobody sees the others, so the page has to read them as the system.
    policies { policy always() { authorize_if expr(id == ^actor(:id)) } }
}
domain! { pub Office; resources { resource Member } }

fn admin() -> Admin {
    let admin = Admin::new([Office::domain()]).unwrap();
    #[cfg(feature = "studio")]
    let admin = {
        let api = ash_api::Api::new([(Member, "read")]).unwrap();
        admin.studio(ash_studio::Studio::new(api))
    };
    admin
        .allow(|actor| actor["role"] == "staff".into())
        .owner(|actor| actor["owner"] == true.into())
        .people(Member::query().filter(expr!(role == "staff")))
}
fn member(name: &str, role: &str, owner: bool) -> Record {
    let input = map! { name: name, email: "secret@example.com", role: role, owner: owner };
    ash::create_input(Member, input, opts! { authorize: false }).unwrap()
}
async fn send(app: &Router, actor: &Record, path: &str, body: Option<Json>) -> (StatusCode, Json) {
    let mut request = Request::builder().uri(path);
    if body.is_some() {
        request = request.method("POST").header("x-ash-admin", "1");
    }
    let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
    let mut request = request.body(body).unwrap();
    request.set_actor(actor.clone());
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Json::Null))
}
fn gift(person: &Record, sections: Json) -> Option<Json> {
    Some(json!({"key": {"id": person.value("id").to_json()}, "sections": sections}))
}

async fn owners_decide(admin: Admin, name: &str) {
    let app = admin.router();
    let (owner, ada) = (member("Olivia", "staff", true), member(name, "staff", false));
    let list = || Some(json!({"resource": Member::resource().name().as_str()}));
    let sections = async |person: &Record| {
        let (status, schema) = send(&app, person, "/data/schema.json", None).await;
        assert_eq!(status, StatusCode::OK, "{schema}");
        schema["me"]["sections"].clone()
    };
    let refused = async |person: &Record, path: &str, body: Option<Json>, code: &str| {
        let (status, answer) = send(&app, person, path, body).await;
        assert_eq!((status, &answer["errors"][0]["code"]), (StatusCode::FORBIDDEN, &json!(code)));
    };
    assert_eq!(sections(&ada).await, json!(["records", "jobs"]));
    assert_eq!(send(&app, &ada, "/data/list", list()).await.0, StatusCode::OK);

    // Only owners give something, and nobody to themselves.
    refused(&ada, "/data/people", Some(json!({})), "not_owner").await;
    refused(&ada, "/data/people/give", gift(&ada, json!(["records", "jobs"])), "not_owner").await;
    let (_, people) =
        send(&app, &owner, "/data/people", Some(json!({"search": name.to_lowercase()}))).await;
    let person = &people["people"][0];
    assert_eq!((&people["count"], &person["name"]), (&json!(1), &json!(name)));
    assert_eq!((&person["stored"], &person["owner"]), (&json!(false), &json!(false)));
    assert!(!people.to_string().contains("example.com"), "{people}");

    // Without a section, there is nothing of it, from the next request on.
    let (status, answer) =
        send(&app, &owner, "/data/people/give", gift(&ada, json!(["jobs"]))).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["person"]["given_by"], "Olivia");
    refused(&ada, "/data/list", list(), "no_section").await;
    let (_, schema) = send(&app, &ada, "/data/schema.json", None).await;
    assert_eq!((&schema["resources"], &schema["domains"]), (&json!([]), &json!([])));
    let jobs = Some(json!({"state": "dead"}));
    assert_eq!(send(&app, &ada, "/data/jobs", jobs.clone()).await.0, StatusCode::OK);
    send(&app, &owner, "/data/people/give", gift(&ada, json!([]))).await;
    refused(&ada, "/data/jobs", jobs, "no_section").await;
    send(&app, &owner, "/data/people/give", gift(&ada, Json::Null)).await;
    assert_eq!(sections(&ada).await, json!(["records", "jobs"]));

    // Owners have everything, whatever somebody sends, and only the people can be given something.
    let (status, answer) = send(&app, &owner, "/data/people/give", gift(&owner, json!([]))).await;
    assert_eq!((status, &answer["errors"][0]["code"]), (StatusCode::CONFLICT, &json!("is_owner")));
    let guest = member("Gus", "guest", false);
    let (status, _) = send(&app, &owner, "/data/people/give", gift(&guest, json!(["jobs"]))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = send(&app, &owner, "/data/people/give", gift(&ada, json!(["all"]))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    #[cfg(feature = "studio")]
    for path in ["/data/studio/blueprint.json", "/data/studio/types.ts"] {
        let give = async |sections: Json| {
            let (status, _) = send(&app, &owner, "/data/people/give", gift(&ada, sections)).await;
            assert_eq!(status, StatusCode::OK);
        };
        refused(&ada, path, None, "no_section").await;
        give(json!(["developer"])).await;
        assert_eq!(send(&app, &ada, path, None).await.0, StatusCode::OK);
        give(json!(["records"])).await;
        refused(&ada, path, None, "no_section").await;
        assert_eq!(send(&app, &owner, path, None).await.0, StatusCode::OK);
        give(Json::Null).await;
    }
}

#[tokio::test]
async fn owners_decide_who_sees_what() {
    owners_decide(admin().permissions_in_memory(), "Ada").await;

    // Without owners, there is no page for it, and nobody sees how everything works.
    let staff = member("Sam", "staff", true);
    let alone = Admin::new([Office::domain()])
        .unwrap()
        .allow(|_| true)
        .sections([Section::Records, Section::Developer]);
    let alone = alone.router();
    let (_, schema) = send(&alone, &staff, "/data/schema.json", None).await;
    assert_eq!(schema["me"]["sections"], json!(["records"]));
    let (status, _) = send(&alone, &staff, "/data/people", Some(json!({}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn permissions_are_kept_in_the_database() {
    use ash_postgres::{CreateTable, Postgres, Repo};
    let Ok(url) = std::env::var("ASH_POSTGRES_URL") else {
        return eprintln!("skipped, because ASH_POSTGRES_URL is not set");
    };
    let start = move || {
        Repo::connect(&url).unwrap().start();
        Postgres::drop_table(ash_admin::Permission).unwrap();
        CreateTable::new(ash_admin::Permission).run().unwrap();
    };
    tokio::task::spawn_blocking(start).await.unwrap();
    owners_decide(admin(), "Grace").await;
}
