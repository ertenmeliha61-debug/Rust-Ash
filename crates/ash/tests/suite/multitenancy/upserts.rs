//! Upserts must not touch or reveal records of other tenants.

use super::*;
use ash::BulkResult;

resource! {
    pub TenancyTicket, domain: TenancyDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id  global? true }
    identities {
        identity :unique_email, [:email], all_tenants?: true, pre_check_with: TenancyDomain
    }
    actions {
        defaults [:read]
        create :open { primary? true  accept [:id, :subject, :email, :secret] }
        create :save { accept [:id, :subject]  upsert? true  upsert_fields [:subject] }
        create :save_all_fields { accept [:id, :subject]  upsert? true }
        create :save_by_email {
            accept [:email, :subject]
            upsert? true
            upsert_identity :unique_email
            upsert_fields [:subject]
        }
        create :save_unless_locked {
            accept [:id, :subject]
            upsert? true
            upsert_fields [:subject]
            upsert_condition expr(subject != "locked")
        }
        create :save_bypass {
            accept [:id, :subject, :org_id]
            multitenancy :bypass
            upsert? true
            upsert_fields [:subject]
        }
    }
    attributes {
        uuid_primary_key :id, writable?: true, public?: true
        attribute :org_id, :string, allow_nil?: false, public?: true
        attribute :subject, :string, public?: true
        attribute :email, :string, public?: true
        attribute :secret, :string, public?: true
    }
}

fn victim() -> Record {
    let input = map! { subject: "theirs", email: "victim@example.com", secret: "secret" };
    create(TenancyTicket::resource(), input, "org2")
}
fn save(input: Map, action: &str, tenant_: &str) -> Result<Record> {
    ash::create_input(TenancyTicket::resource(), input, tenant(tenant_).action(action))
}
fn by_id(victim: &Record) -> Map {
    map! { id: id(victim), subject: "hello" }
}
fn by_email() -> Map {
    map! { email: "victim@example.com", subject: "hello" }
}
#[track_caller]
fn assert_untouched(victim: &Record) {
    let ticket = ash::get(TenancyTicket::resource(), id(victim), tenant("org2")).unwrap();
    assert_eq!(ticket["org_id"], "org2".into());
    assert_eq!(ticket["subject"], "theirs".into());
}

#[test]
fn records_of_other_tenants_are_stale() {
    let victim = victim();
    let opts = || tenant("org1").action("save").return_skipped_upsert(true);
    let skipped = ash::create_input(TenancyTicket::resource(), by_id(&victim), opts());
    for result in [
        save(by_id(&victim), "save", "org1"),
        save(by_id(&victim), "save_unless_locked", "org1"),
        skipped,
    ] {
        let error = result.unwrap_err();
        assert!(error.errors().iter().any(|e| e.kind() == ErrorKind::StaleRecord), "{error}");
        assert!(!format!("{error:?}").contains("secret"));
        assert_untouched(&victim);
    }
    save(by_id(&victim), "save_all_fields", "org1").unwrap_err();
    assert_untouched(&victim);
    let error = save(by_email(), "save_by_email", "org1").unwrap_err();
    assert!(!format!("{error:?}").contains("secret"));
    assert_untouched(&victim);
}

#[test]
fn records_of_the_same_tenant_are_updated() {
    let victim = victim();
    for (input, action) in [
        (by_id(&victim), "save"),
        (by_id(&victim), "save_unless_locked"),
        (by_email(), "save_by_email"),
    ] {
        let saved = save(input, action, "org2").unwrap();
        assert_eq!(id(&saved), id(&victim));
        assert_eq!(saved["org_id"], "org2".into());
        assert_eq!(saved["subject"], "hello".into());
        assert_eq!(saved["secret"], "secret".into());
    }
}

#[test]
fn bypassing_multitenancy() {
    let input = by_id(&victim()).with("org_id", "org1");
    let saved = save(input, "save_bypass", "org1").unwrap();
    assert_eq!(saved["org_id"], "org2".into());
    assert_eq!(saved["subject"], "hello".into());
}

#[test]
fn bulk_upserts() {
    let victim = victim();
    let save = |input: Map, action: &str, tenant_: &str, skipped: bool| -> BulkResult {
        let opts =
            tenant(tenant_).return_records(true).return_errors(true).return_skipped_upsert(skipped);
        ash::bulk_create(vec![input], TenancyTicket::resource(), action, opts)
    };
    for (input, action, skipped) in [
        (by_id(&victim), "save", false),
        (by_id(&victim), "save", true),
        (by_email(), "save_by_email", false),
    ] {
        let result = save(input, action, "org1", skipped);
        assert!(!format!("{result:?}").contains("secret"));
        let records = result.records.unwrap_or_default();
        assert!(records.iter().all(|record| id(record) != id(&victim)));
        assert_untouched(&victim);
    }
    let records = save(by_id(&victim), "save", "org2", false).records.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["org_id"], "org2".into());
    assert_eq!(records[0]["subject"], "hello".into());
}
