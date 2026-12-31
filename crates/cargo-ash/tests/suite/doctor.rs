//! What `cargo ash doctor` finds in the definitions of an application.

use ash::describe::{ActionDescription, Feature, FeatureKind, Place, Said, Trigger, TriggerKind};
use ash::prelude::*;
use ash::resource::{Extension, SectionSpec};
use ash::tasks::{Finding, add_check, run_for};
use ash::types::{ConstraintKind, ConstraintSpec};
use serde_json::Value as Json;

/// Has the name and section of the one in `ash-api`.
struct Expose;
impl Extension for Expose {
    fn name(&self) -> Atom {
        atom!("Ash.Api.Expose")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let atoms = ConstraintKind::ListOf(Box::new(ConstraintKind::Atom));
        vec![SectionSpec::new("api").option(ConstraintSpec::new("actions", atoms, "For clients"))]
    }
}
/// Runs `:close_month` at certain times, and limits `:place`.
struct Nightly;
impl Extension for Nightly {
    fn name(&self) -> Atom {
        atom!("Nightly")
    }
    fn describe_action(&self, _: Resource, action: &Action) -> ActionDescription {
        let said = || Said::new("매일 밤", "毎晩", "Every night", "每天晚上", "每天晚上");
        match action.name.as_str() {
            "close_month" => ActionDescription::default().trigger(Trigger {
                kind: TriggerKind::Schedule,
                name: action.name,
                title: said(),
                code: Some("0 3 * * *".into()),
                timezone: None,
                condition: None,
                notes: vec![],
            }),
            "place" => ActionDescription::default().feature(Feature::new(
                Place::First,
                FeatureKind::Limit,
                said(),
            )),
            _ => ActionDescription::default(),
        }
    }
}

resource! {
    pub Account, domain: Shop, data_layer: Ets, extensions: [Expose];
    api { actions [:read, :sign_up] }
    attributes {
        uuid_primary_key :id
        attribute :email, :string, public?: true, sensitive?: true
        attribute :password_hash, :string
        attribute :reset_token, :string, public?: true
        attribute :token_count, :integer
    }
    actions { defaults [:read]  create :sign_up { argument :password, :string } }
}
resource! {
    pub Order, domain: Shop, data_layer: Ets, authorizers: [PolicyAuthorizer],
        extensions: [Expose, Nightly];
    resource { labels [ko: "주문", ja: "注文", en: "Order", zh_TW: "訂單", zh_CN: "订单"] }
    api { actions [:search, :place, :cancel] }
    attributes {
        uuid_primary_key :id
        attribute :item, :string, public?: true, labels: [ko: "상품", en: "Item"]
    }
    actions {
        defaults [:read]
        read :search { primary? false  pagination keyset?: true }
        create :place { accept [:item] }
        update :cancel { accept [] }
        action :close_month { public? false  run |_, _| Ok(()) }
    }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type([:read, :update]) { authorize_if actor_present() }
    }
}
resource! {
    pub Locked, domain: Shop, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    api { actions [:read, :all] }
    attributes { uuid_primary_key :id }
    actions { defaults [:read]  read :all { primary? false } }
}
domain! {
    pub Shop, validate_config_inclusion?: false;
    resources { resource Account  resource Order  resource Locked }
}
resource! {
    pub Note, domain: Notes, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions { defaults [:read] }
}
domain! { pub Notes, validate_config_inclusion?: false; resources { resource Note } }

fn doctor(domain: Domain, args: &[&str]) -> (String, ash::Result<()>) {
    let mut out = vec![];
    let result = run_for(&[domain], ["doctor"].iter().chain(args).copied(), &mut out);
    (String::from_utf8(out).unwrap(), result)
}

#[test]
fn finds_what_is_not_ready_for_production() {
    add_check("disk", || vec![Finding::warning("The disk is full.", "Remove something.")]);
    add_check("broken", || panic!("no idea"));
    let (json, result) = doctor(Shop::domain(), &["--json"]);
    let error = result.expect_err("there are errors").to_string();
    assert!(error.contains("Found 4 errors, "), "{error}");
    let report: Json = serde_json::from_str(&json).unwrap();
    assert_eq!((&report["ok"], &report["resources"]), (&false.into(), &3.into()));
    let found: Vec<String> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        // These depend on where the test runs
        .filter(|finding| finding["check"] != "environment")
        .map(|finding| {
            assert!(finding["help"].as_str().is_some_and(|help| !help.is_empty()), "{finding}");
            let text = |key: &str| finding[key].as_str().unwrap_or("-").to_owned();
            let subject = text("subject").replace("suite::doctor::", "");
            format!("{} {} {subject}: {}", text("severity"), text("check"), text("problem"))
        })
        .collect();
    let expected = [
        "error access Account: Everybody can call read, sign_up: it has no authorizer.",
        "error access Locked: Nobody is allowed to do anything: it has no policies.",
        "error secrets Account.reset_token: It looks like a secret, and clients can read it.",
        "error broken -: The check itself has failed: no idea",
        "warning secrets Account.email: It is `sensitive?` and `public?`, so clients can read it.",
        "warning secrets Account.password_hash: It looks like a secret, but is shown in logs and \
         errors.",
        "warning secrets Account.sign_up: The argument `password` looks like a secret, but is \
         shown in logs and errors.",
        "warning jobs -: These need a queue for jobs, and none is set where Ash is configured: \
         Order.close_month.",
        "warning disk -: The disk is full.",
        "hint access Order: The policies always allow place, also without signing in.",
        "hint pages Locked: all has no `max_page_size` of its own. Only the limit of the \
         interface counts.",
        "hint store -: These have a cache, a limit or a lock, which servers share: Order.place.",
        "hint labels -: 10 names have no translation in ko, ja, en, zh-TW, zh-CN: Account, \
         Account.email, Account.reset_token, Account.sign_up, Account.sign_up(password) and 5 more.",
        "hint labels -: 1 name has no translation in ja, zh-TW, zh-CN: Order.item.",
    ];
    assert_eq!(found, expected, "{json}");

    // The same for people
    let (text, _) = doctor(Shop::domain(), &[]);
    let start = "error: suite::doctor::Account: Everybody can call read, sign_up: it has no \
                 authorizer.\n  Run `cargo ash extend suite::doctor::Account policies`";
    assert!(text.starts_with(start), "{text}");
    assert!(text.contains("\nChecked 1 domain with 3 resources: 4 errors, "), "{text}");
}

#[test]
fn hints_and_warnings_do_not_fail() {
    let (text, result) = doctor(Notes::domain(), &[]);
    // Tests of others may have added checks
    let has_errors = text.contains("error: ");
    assert!(result.is_ok() != has_errors, "{text}");
    assert!(text.contains("hint: 1 name has no translation in ko, ja, en, zh-TW, zh-CN: Note."));
    // Tests do not sign keysets
    let (_, result) = doctor(Notes::domain(), &["--strict"]);
    assert!(result.unwrap_err().to_string().contains("warning"));
}
#[test]
fn a_single_check_can_be_run() {
    add_check("disk", || vec![Finding::warning("The disk is full.", "Remove something.")]);
    let (text, result) = doctor(Shop::domain(), &["--check", "disk"]);
    assert!(text.starts_with("warning: The disk is full."), "{text}");
    assert!(text.contains("no problems") || text.contains(": 1 warning."), "{text}");
    result.unwrap();
    doctor(Shop::domain(), &["--check=disk", "--strict"]).1.unwrap_err();

    // Nobody should think that this has found nothing.
    let error = doctor(Shop::domain(), &["--check", "disks"]).1.unwrap_err().to_string();
    assert!(error.contains("There is no check `disks`. There are definitions, "), "{error}");
    let error = doctor(Shop::domain(), &["--check", "logic"]).1.unwrap_err().to_string();
    assert!(error.contains("ash_studio::add_check"), "{error}");
}
