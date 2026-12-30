//! `documentation/topics/resources/calculations.md`

use super::*;
use ash::CalculationContext;
use ash::resource::calculation::Calculation;
use ash::sort::SortOrder;

/// Concatenates fields, with a separator that is given as an argument.
pub struct Concat {
    keys: Vec<Atom>,
}
fn concat(keys: &[&str]) -> Concat {
    Concat { keys: keys.iter().map(|key| Atom::new(key)).collect() }
}
impl Calculation for Concat {
    fn init(&self) -> Result<()> {
        if self.keys.is_empty() {
            return Err("Expected a `keys` option for which keys to concat".into());
        }
        Ok(())
    }
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        self.keys.clone().into()
    }
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        let separator = context.arg("separator").to_string();
        let join = |record: &Record| {
            let values: Vec<String> =
                self.keys.iter().map(|key| record.value(*key).to_string()).collect();
            values.join(&separator).into()
        };
        Ok(Some(records.iter().map(join).collect()))
    }
}

new_type! {
    /// A user and a status.
    pub UserAndStatus, subtype_of: :map, constraints: [
        fields: [
            user: [type: :struct, constraints: [instance_of: User]],
            status: [type: :atom, constraints: [one_of: [:active, :inactive]]]
        ]
    ]
}

resource! {
    pub Organization, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id }
    relationships { has_many :users, User }
    calculations {
        calculate :user_statuses, {:array, UserAndStatus}, |organizations, _context| {
            Ok(organizations.iter().map(|organization| {
                let status = |user: &Record| {
                    let status = if user["active"].is_truthy() { "active" } else { "inactive" };
                    Value::from(map! { user: user.clone(), status: Atom::new(status) })
                };
                organization.related_list("users").iter().map(status).collect()
            }).collect())
        } { load [users: [:active]] }
    }
}
resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :first_name, :string
        attribute :last_name, :string
        attribute :active, :boolean, default: true
        attribute :score, :integer, default: 1
    }
    relationships {
        belongs_to :organization, Organization
        belongs_to :friend, User
        has_many :friends, User, destination_attribute: :friend_id
    }
    aggregates { count :friend_count, :friends }
    calculations {
        calculate :name, :string, expr(first_name <> " " <> last_name)
        calculate :full_name, :string, (concat(&["first_name", "last_name"])) {
            argument :separator, :string {
                allow_nil? false
                constraints [allow_empty?: true, trim?: false]
                default ""
            }
        }
        calculate :expr_full_name, :string, expr(first_name <> ^arg(:separator) <> last_name) {
            argument :separator, :string, allow_nil?: false,
                constraints: [allow_empty?: true, trim?: false]
        }
        calculate :display_name, :string, expr(first_name), allow_nil?: false

        calculate :auto_name, :auto, expr(first_name <> " " <> last_name)
        calculate :is_active, :auto, expr(active == true)
        calculate :score_plus_one, :auto, expr(score + 1)
        calculate :friends_name, :auto, expr(friend.first_name)
        calculate :name_length, :auto, expr(string_length(auto_name))
        calculate :friends_plus_one, :auto, expr(friend_count + 1)
        calculate :either, :auto, expr(if active { score } else { 0 })
        calculate :summary, :auto, expr(%{name: first_name, next: score_plus_one})
    }
}

fn users() -> Query {
    Query::new(User::resource())
}
fn zach() -> Record {
    create(User, map! { first_name: "Zach", last_name: "Daniel" })
}
fn separated(separator: &str) -> Map {
    map! { separator: separator }
}

#[test]
fn types_are_found() {
    let friend = create(User, map! { first_name: "Tobey", last_name: "Maguire", score: 5 });
    let input = map! { first_name: "Zach", last_name: "Daniel", friend_id: friend["id"].clone() };
    let zach = create(User, input);
    for (name, type_, value) in [
        ("auto_name", "string", Value::from("Zach Daniel")),
        ("is_active", "boolean", true.into()),
        ("score_plus_one", "integer", 2.into()),
        ("friends_name", "string", "Tobey".into()),
        ("name_length", "integer", 11.into()),
        ("friends_plus_one", "integer", 1.into()),
        ("either", "integer", 1.into()),
        ("summary", "map", map! { name: "Zach", next: 2 }.into()),
    ] {
        let definition = User::resource().calculation(Atom::new(name)).unwrap();
        assert_eq!(definition.type_, TypeRef::from(type_), "{name}");
        assert_eq!(ash::load(zach.clone(), name, ()).unwrap()[name], value, "{name}");
    }
    let summary = User::resource().calculation(atom!("summary")).unwrap();
    let fields = summary.constraints.get_keyword("fields").unwrap();
    assert_eq!(fields.keys().collect::<Vec<_>>(), [atom!("name"), atom!("next")]);
}

#[test]
fn modules() {
    let zach = zach();
    let full_name =
        |load: LoadStatement| ash::load(zach.clone(), load, ()).unwrap().value("full_name");
    assert_eq!(full_name("full_name".into()), "ZachDaniel".into());
    assert_eq!(full_name(load![full_name: { separator: "," }]), "Zach,Daniel".into());
    assert_eq!(full_name(("full_name", separated(" ")).into()), "Zach Daniel".into());

    let query = users().calculate("custom", "string", concat(&["first_name"]), separated(","));
    let user = ash::read_one(query, ()).unwrap().unwrap();
    assert_eq!(user.calculations.get(&"custom".into()), Some(&"Zach".into()));
    let query = users().calculate("custom", "string", concat(&[]), separated(","));
    let error = ash::read(query, ()).unwrap_err();
    assert!(error.to_string().contains("Expected a `keys` option"), "{error}");
}

#[test]
fn arguments_in_filters_and_sorts() {
    zach();
    create(User, map! { first_name: "Tobey", last_name: "Maguire" });
    let query = users().filter(expr!(expr_full_name(separator: " ") == "Zach Daniel"));
    assert_eq!(read(query, "first_name"), texts(["Zach"]));
    let sorted = users().sort(("expr_full_name", separated(" "), SortOrder::Asc));
    assert_eq!(read(sorted, "first_name"), texts(["Tobey", "Zach"]));
}

#[test]
fn nils_are_not_checked() {
    let nameless = create(User, map! {});
    assert_eq!(ash::load(nameless, "display_name", ()).unwrap()["display_name"], Value::Nil);
}

#[test]
fn under_another_name() {
    let load = load![
        full_name: { separator: " ", as: :full_name_with_spaces },
        full_name: { separator: ",", as: :full_name_with_commas },
    ];
    let zach = ash::load(zach(), load, ()).unwrap();
    for (name, expected) in
        [("full_name_with_spaces", "Zach Daniel"), ("full_name_with_commas", "Zach,Daniel")]
    {
        assert_eq!(zach.calculations.get_name(name), Some(&expected.into()));
    }
    assert!(zach["full_name"].is_not_loaded());
}

#[test]
fn loading_through() {
    let organization = create(Organization, map! {});
    for (first, last, active) in [("Zach", "Daniel", true), ("Tobey", "Maguire", false)] {
        let organization = organization["id"].clone();
        let input = map! {
            first_name: first, last_name: last, active: active, organization_id: organization
        };
        create(User, input);
    }
    let statuses = |load: LoadStatement| {
        let organization = ash::load(organization.clone(), load, ()).unwrap();
        let mut statuses = organization["user_statuses"].as_list().unwrap().to_vec();
        statuses.sort_by_key(|status| status.field("status"));
        statuses
    };
    let plain = statuses("user_statuses".into());
    assert_eq!(plain[0].field("status"), atom!("active").into());
    assert_eq!(plain[1].field("status"), atom!("inactive").into());
    assert!(plain[0].field("user").field("full_name").is_not_loaded());
    let through = load![user_statuses: { %{}, [user: [full_name: { separator: " " }]] }];
    let names: Vec<Value> =
        statuses(through).iter().map(|status| status.field("user").field("full_name")).collect();
    assert_eq!(names, texts(["Zach Daniel", "Tobey Maguire"]));
}
