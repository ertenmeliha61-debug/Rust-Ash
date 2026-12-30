//! Keysets without a signing secret, which clients can change.

use super::*;
use ash::data_layer::ets::Ets;
use ash::page::PageOpts;
use ash::policy::*;
use base64::Engine;

domain! { pub Domain; resources { resource Employee } }

resource! {
    /// Only the managers of an employee know the salary.
    pub Employee, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :salary, :integer, public?: true
        attribute :rank, :integer
        attribute :manager, :string, public?: true
        attribute :fired, :boolean, public?: true, default: false
    }
    calculations {
        calculate :bonus, :integer, expr(salary * 2), public?: true
    }
    actions {
        defaults [create: [:id, :salary, :rank, :manager, :fired]]
        read :read { primary? true  pagination keyset?: true, required?: false }
    }
    policies {
        policy always() { authorize_if expr(fired == false) }
    }
    field_policies {
        private_fields :include
        field_policy [:salary, :bonus] { authorize_if expr(manager == ^actor(:id)) }
        field_policy :* { authorize_if always() }
    }
}

fn employ(id: i64, salary: impl Into<Value>, manager: &str) -> Record {
    seed(Employee, map! { id: id, salary: salary.into(), rank: 10 - id, manager: manager })
}
fn page(sort: &str, page: PageOpts) -> Result<Vec<i64>> {
    let query = Query::new(Employee).sort([sort, "id"]);
    let opts = opts! { actor: map! { id: "me" } }.page(page);
    Ok(ash::read(query, opts)?
        .into_records()
        .iter()
        .map(|r| r.value("id").as_int().unwrap() as i64)
        .collect())
}
fn forged(values: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(values)
}
fn after(sort: &str, keyset: &str) -> Result<Vec<i64>> {
    page(sort, PageOpts::new().after(keyset).limit(10))
}
fn before(sort: &str, keyset: &str) -> Result<Vec<i64>> {
    page(sort, PageOpts::new().before(keyset).limit(10))
}

/// Salaries: 1 has 10 and 4 has 40, which is visible, 2 has 20 and 3 has 30, which is not.
fn staff() -> Vec<Record> {
    vec![employ(1, 10, "me"), employ(2, 20, "other"), employ(3, 30, "other"), employ(4, 40, "me")]
}

#[test]
fn changed_keysets_do_not_reveal_hidden_values() {
    staff();
    for (sort, times) in [("salary", 1), ("bonus", 2)] {
        // Whatever is asked for, the hidden records only are where the visible ones show them.
        for salary in [10, 15, 20, 25, 30, 35, 39] {
            let keyset = forged(&format!("[{}, 0]", salary * times));
            let expected = if salary == 10 { vec![1, 2, 3, 4] } else { vec![2, 3, 4] };
            assert_eq!(after(sort, &keyset).unwrap(), expected, "{sort} {salary}");
            let expected = if salary == 10 { vec![] } else { vec![1, 2, 3] };
            assert_eq!(before(sort, &keyset).unwrap(), expected, "{sort} {salary}");
        }
        assert_eq!(after(sort, &forged("[90, 0]")).unwrap(), Vec::<i64>::new());
        assert_eq!(before(sort, &forged("[90, 0]")).unwrap(), [1, 2, 3, 4]);
        assert_eq!(after(sort, &forged("[0, 0]")).unwrap(), [1, 2, 3, 4]);
    }
}

#[test]
fn values_of_records_that_can_not_be_read_do_not_count() {
    staff();
    let fired = map! { id: 9, salary: 25, manager: "me", fired: true };
    seed(Employee, fired);
    assert_eq!(after("salary", &forged("[26, 0]")).unwrap(), [2, 3, 4]);
}

#[test]
fn pages_can_be_read_one_after_the_other() {
    staff();
    employ(5, Value::Nil, "me");
    employ(6, Value::Nil, "other");
    for sort in ["salary", "bonus", "rank"] {
        let query = || Query::new(Employee).sort([sort, "id"]);
        let actor = || opts! { actor: map! { id: "me" } };
        let all = ash::read(query(), actor()).unwrap().into_records();
        let ids = |records: &[Record]| -> Vec<Value> {
            records.iter().map(|record| record.value("id")).collect()
        };
        let mut found = vec![];
        let mut keysets = vec![];
        let mut keyset: Option<String> = None;
        loop {
            let page = PageOpts { after: keyset.take(), ..PageOpts::new().limit(1) };
            let records = ash::read(query(), actor().page(page)).unwrap().into_records();
            let Some(last) = records.last() else { break };
            keyset = last.get_metadata("keyset").and_then(Value::as_str).map(str::to_owned);
            keysets.extend(keyset.clone());
            found.extend(records);
        }
        assert_eq!(ids(&found), ids(&all), "{sort}");
        for (index, keyset) in keysets.iter().enumerate() {
            let page = PageOpts::new().before(keyset.as_str()).limit(10);
            let records = ash::read(query(), actor().page(page)).unwrap().into_records();
            assert_eq!(ids(&records), ids(&all[..index]), "{sort}");
        }
    }
}

#[test]
fn a_record_that_is_gone_is_replaced_by_the_one_before_it() {
    staff();
    let keyset = {
        let page = PageOpts::new().limit(1).after(forged("[39, 0]"));
        let query = Query::new(Employee).sort(["salary", "id"]);
        let opts = opts! { actor: map! { id: "me" } }.page(page);
        let records = ash::read(query, opts).unwrap().into_records();
        assert_eq!(records[0]["id"], 2.into());
        records[0].get_metadata("keyset").unwrap().to_string()
    };
    // It refers to the record, because the value is hidden.
    assert_eq!(after("salary", &keyset).unwrap(), [3, 4]);
    let last = forged("[40, 4]");
    assert_eq!(before("salary", &last).unwrap(), [1, 2, 3]);
    assert_eq!(after("salary", &last).unwrap(), Vec::<i64>::new());
}

#[test]
fn keysets_never_hold_values_of_private_fields() {
    staff();
    let error = after("rank", &forged("[7, 0]")).unwrap_err();
    assert!(error.has_kind(ErrorKind::InvalidKeyset), "{error}");
}

#[test]
fn expressions_with_fields_that_can_be_hidden_refer_to_records() {
    staff();
    let query = || {
        use ash::sort::SortOrder::Asc;
        Query::new(Employee).sort([(expr!(salary + 1), Asc)]).sort(["id"])
    };
    let read = |page: PageOpts| {
        let opts = opts! { actor: map! { id: "me" } }.page(page);
        ash::read(query(), opts).map(|found| found.into_records())
    };
    let first = read(PageOpts::new().limit(1)).unwrap();
    let keyset = first[0].get_metadata("keyset").unwrap().to_string();
    let decoded = base64::engine::general_purpose::STANDARD.decode(&keyset).unwrap();
    assert_eq!(String::from_utf8(decoded).unwrap(), r#"{"ref":[1]}"#);
    let second = read(PageOpts::new().limit(1).after(keyset)).unwrap();
    assert_eq!(second[0]["id"], 2.into());
    let error = read(PageOpts::new().limit(1).after(forged("[21, 0]"))).unwrap_err();
    assert!(error.has_kind(ErrorKind::InvalidKeyset), "{error}");
}
