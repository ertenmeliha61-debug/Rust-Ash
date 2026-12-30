//! The example of `docs/extensions.md`. All of its code blocks have to be in this file.

use ash::Subject;
use ash::authorizer::*;
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::resource::transformers::Transformer;
use ash::resource::verifiers::Verifier;
use ash::resource::*;
use ash::types::{ConstraintKind, ConstraintSpec};
use std::sync::{Arc, Mutex};

/// Logs changes, and can freeze a resource.
pub struct Audit;
impl Extension for Audit {
    fn name(&self) -> Atom {
        atom!("MyApp.Audit")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let track = EntitySpec::new("track", &["field"])
            .option(option("field", ConstraintKind::Atom, "The field to log").required())
            .option(option("as", ConstraintKind::Atom, "Its name in the log"));
        vec![
            SectionSpec::new("audit")
                .option(option("timestamps?", ConstraintKind::Bool, "Add timestamps").default(true))
                .option(option("frozen?", ConstraintKind::Bool, "Forbid changes").default(false))
                .entity(track),
        ]
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddTimestamps]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&TrackedFieldsExist]
    }
    fn authorizer(&self) -> Option<&'static dyn Authorizer> {
        Some(&Freezer)
    }
    fn notifier(&self) -> Option<&'static dyn Notifier> {
        Some(&Logger)
    }
    fn verify_domain(&self, domain: Domain) -> Result<()> {
        let uses_audit = |r: &&Resource| r.extensions().iter().any(|e| e.name() == self.name());
        match domain.resources().iter().find(|resource| !uses_audit(resource)) {
            Some(resource) => Err(resource.error(&["audit"], "has to use the extension Audit")),
            None => Ok(()),
        }
    }
}

/// The fields to log, with their name in the log.
pub fn tracked_fields(resource: Resource) -> Vec<(Atom, Atom)> {
    let track = |track: &DslEntity| {
        let field = track.options.get_atom("field")?;
        Some((field, track.options.get_atom("as").unwrap_or(field)))
    };
    let audit = resource.section("audit");
    audit.into_iter().flat_map(|audit| audit.entities("track")).filter_map(track).collect()
}
pub fn is_frozen(resource: Resource) -> bool {
    resource.section_option("audit", "frozen?") == Some(&Value::Bool(true))
}

struct AddTimestamps;
impl Transformer for AddTimestamps {
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        if dsl.section_option("audit", "timestamps?") == Some(&Value::Bool(true)) {
            dsl.push_new(Attribute::create_timestamp("inserted_at"))
                .push_new(Attribute::update_timestamp("updated_at"));
        }
        Ok(())
    }
}

struct TrackedFieldsExist;
impl Verifier for TrackedFieldsExist {
    fn verify(&self, resource: Resource) -> Result<()> {
        for (field, _) in tracked_fields(resource) {
            if resource.attribute(field).is_none() {
                let message = format!("there is no attribute `{field}`");
                return Err(resource.error(&["audit", "track"], message));
            }
        }
        Ok(())
    }
}

pub static LOG: Mutex<Vec<String>> = Mutex::new(vec![]);

struct Logger;
impl Notifier for Logger {
    fn notify(&self, notification: &Notification) {
        let (Some(resource), Some(record)) = (notification.resource, &notification.data) else {
            return;
        };
        let action = notification.action_name().unwrap_or(atom!("unknown"));
        for (field, name) in tracked_fields(resource) {
            let entry = format!("{action} {} {name}: {}", resource.short_name(), record[&field]);
            LOG.lock().unwrap().push(entry);
        }
    }
}

struct Freezer;
impl Authorizer for Freezer {
    fn name(&self) -> Atom {
        atom!("MyApp.Audit.Freezer")
    }
    fn initial_state(
        &self,
        _actor: &Value,
        _resource: Resource,
        _action: &Arc<Action>,
        _domain: Option<Domain>,
    ) -> AuthorizerState {
        Arc::new(())
    }
    fn strict_check(
        &self,
        state: AuthorizerState,
        context: &AuthorizerContext,
    ) -> StrictCheckResult {
        let subject = context.subject.as_deref().expect("there is always something to authorize");
        match subject {
            Subject::Changeset(changeset) if is_frozen(changeset.resource) => {
                StrictCheckResult::Error(self.exception(ForbiddenReason::Forbidden, &state))
            }
            _ => StrictCheckResult::Authorized(state),
        }
    }
    fn check(&self, _state: &AuthorizerState, _context: &AuthorizerContext) -> CheckResult {
        CheckResult::Authorized
    }
}

resource! {
    pub Article, domain: Newspaper, data_layer: Ets, extensions: [Audit];

    audit {
        track :title
        track :body, as: :text
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :body, :string, public?: true
    }
    actions { defaults [:read, create: :*, update: :*] }
}
resource! {
    pub Edition, domain: Newspaper, data_layer: Ets, extensions: [Audit];

    audit { timestamps? false  frozen? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, create: :*] }
}
domain! {
    pub Newspaper, extensions: [Audit];
    resources { resource Article  resource Edition }
}

#[test]
fn definitions_are_valid() {
    Newspaper::domain().verify().unwrap();
    assert!(Article::resource().attribute("inserted_at").is_some());
    assert!(Edition::resource().attribute("inserted_at").is_none());
}

#[test]
fn changes_are_logged_unless_they_are_forbidden() {
    let input = map! { title: "Rust", body: "It is fast" };
    ash::create_input(Article, input, ()).unwrap();
    assert_eq!(
        *LOG.lock().unwrap(),
        ["create article title: Rust", "create article text: It is fast"]
    );

    let error = ash::create_input(Edition, map! {}, ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden);
}

#[test]
fn mistakes_are_reported() {
    let article = |name: &str, section: DslSection| {
        let dsl = Article::dsl().tap(|dsl| {
            dsl.name = Atom::new(name);
            dsl.sections.insert(atom!("audit"), section);
        });
        dsl.build()
    };
    let track =
        |options| DslEntity { name: atom!("track"), args: vec![], options, entities: vec![] };

    let options = kw! { "frozen": true };
    let error = article("Typo", DslSection { options, ..Default::default() }).unwrap_err();
    assert!(error.to_string().contains("unknown options [:frozen]"), "{error}");
    let entities = vec![track(kw! { as: atom!("text") })];
    let error = article("Incomplete", DslSection { entities, ..Default::default() }).unwrap_err();
    assert!(error.to_string().contains("required :field option not found"), "{error}");

    let entities = vec![track(kw! { field: atom!("nope") })];
    let resource = article("Unknown", DslSection { entities, ..Default::default() }).unwrap();
    let error = resource.verify().unwrap_err();
    assert!(error.to_string().contains("there is no attribute `nope`"), "{error}");
}

/// Every code block of the guide is part of this file, apart from indentation.
#[test]
fn guide_is_up_to_date() {
    let normalize = |code: &str| code.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    let example = normalize(include_str!("extension_guide.rs"));
    let guide = include_str!("../../../../docs/extensions.md");
    let blocks: Vec<&str> =
        guide.split("```rust\n").skip(1).filter_map(|rest| rest.split("```").next()).collect();
    assert!(blocks.len() > 5);
    for part in blocks.iter().flat_map(|block| block.split("// ...\n")) {
        assert!(example.contains(normalize(part).trim()), "not part of the example:\n{part}");
    }
}
