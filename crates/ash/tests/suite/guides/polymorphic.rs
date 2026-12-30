//! `documentation/how-to/polymorphic-relationships.livemd`

use super::*;
use ash::CalculationContext;
use ash::resource::calculation::Calculation;

domain! {
    pub Finance, validate_config_inclusion?: false;
    resources {
        resource BankAccount
        resource SavingsAccount
        resource CheckingAccount
    }
}
resource! {
    pub BankAccount, domain: Finance, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :destroy, create: [:account_number, :type]] }
    attributes {
        uuid_primary_key :id
        attribute :account_number, :integer, allow_nil?: false
        attribute :type, :atom, constraints: [one_of: [:checking, :savings]]
    }
    calculations {
        calculate :implementation, AccountImplementation, GetAccountImplementation {
            allow_nil? false
        }
        calculate :interest_rate, :decimal, expr(
            if type == :savings {
                savings_account.interest_rate
            } else {
                0
            }
        )
    }
    relationships {
        has_one :checking_account, CheckingAccount
        has_one :savings_account, SavingsAccount
    }
}
resource! {
    pub CheckingAccount, domain: Finance, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :destroy, create: [:bank_account_id]] }
    attributes { uuid_primary_key :id }
    identities { identity :unique_bank_account, [:bank_account_id], pre_check?: true }
    relationships { belongs_to :bank_account, BankAccount { allow_nil? false } }
}
resource! {
    pub SavingsAccount, domain: Finance, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :destroy, create: [:bank_account_id, :interest_rate]] }
    attributes {
        uuid_primary_key :id
        attribute :interest_rate, :decimal
    }
    identities { identity :unique_bank_account, [:bank_account_id], pre_check?: true }
    relationships { belongs_to :bank_account, BankAccount { allow_nil? false } }
}
new_type! {
    pub AccountImplementation, subtype_of: :union, constraints: [
        types: [
            checking: [type: :struct, constraints: [instance_of: CheckingAccount]],
            savings: [type: :struct, constraints: [instance_of: SavingsAccount]]
        ]
    ]
}
struct GetAccountImplementation;
impl Calculation for GetAccountImplementation {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        ["checking_account", "savings_account"].into()
    }
    /// This ensures that all attributes are selected by default on the related loads we depend on.
    fn strict_loads(&self) -> bool {
        false
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let implementation = |record: &Record| {
            for (name, relationship) in
                [("checking", "checking_account"), ("savings", "savings_account")]
            {
                if let Some(account) = record.related(relationship) {
                    return Value::union(name, account.clone());
                }
            }
            Value::Nil
        };
        Ok(Some(records.iter().map(implementation).collect()))
    }
}

fn accounts() -> [Record; 2] {
    let checking =
        ash::create_input(BankAccount, map! { account_number: 1, type: atom!("checking") }, ());
    let savings =
        ash::create_input(BankAccount, map! { account_number: 2, type: atom!("savings") }, ());
    let accounts = [checking.unwrap(), savings.unwrap()];
    let id = |index: usize| accounts[index]["id"].clone();
    ash::create_input(CheckingAccount, map! { bank_account_id: id(0) }, ()).unwrap();
    let savings = map! { bank_account_id: id(1), interest_rate: "0.02" };
    ash::create_input(SavingsAccount, savings, ()).unwrap();
    accounts
}

#[test]
fn one_of_two_relationships() {
    let load = ["checking_account", "savings_account"];
    let accounts = ash::load(accounts().to_vec(), load, ()).unwrap();
    let found = |account: &Record| load.map(|name| account.related(name).is_some());
    assert_eq!([found(&accounts[0]), found(&accounts[1])], [[true, false], [false, true]]);
}

#[test]
fn as_a_union() {
    let accounts = ash::load(accounts().to_vec(), "implementation", ()).unwrap();
    for (account, name) in accounts.iter().zip(["checking", "savings"]) {
        let implementation = account["implementation"].as_union().unwrap();
        assert_eq!(implementation.type_name, name);
        assert_eq!(implementation.value.field("bank_account_id"), account["id"]);
        assert!(!implementation.value.field("id").is_nil());
        assert!(account["savings_account"].is_not_loaded());
    }
    let query = Query::new(BankAccount).load("implementation").sort("account_number");
    assert_eq!(read(query, "implementation").len(), 2);
}

#[test]
fn fields_of_one_kind() {
    accounts();
    let query = Query::new(BankAccount).filter(expr!(interest_rate > 0.01));
    assert_eq!(read(query, "account_number"), [2.into()]);
}
