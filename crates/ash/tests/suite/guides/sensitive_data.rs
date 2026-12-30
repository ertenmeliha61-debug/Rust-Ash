//! `documentation/topics/security/sensitive-data.md`. For `show_sensitive`, see `tests/config.rs`.

use super::*;

resource! {
    pub Account, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :public_title, :string, public?: true
        attribute :note, :string
        attribute :email, :string, public?: true, sensitive?: true
    }
    calculations {
        calculate :lowercase, :string, expr(string_downcase(email)), public?: true, sensitive?: true
        calculate :title_length, :integer, expr(string_length(public_title))
    }
    aggregates {
        first :first_token, :tokens, :text { sensitive? true }
        count :token_count, :tokens
    }
    relationships { has_many :tokens, Token }
    actions {
        default_accept [:public_title, :email]
        defaults [:read, create: :*]
        create :create_with_private_argument {
            argument :private_name, :string, public?: false
            change set_attribute(:note, ^arg(:private_name))
        }
        create :register {
            argument :password, :string, sensitive?: true
            argument :plan, :string
        }
        read :by_note {
            argument :note, :string, public?: false
            filter expr(note == ^arg(:note))
        }
        read :by_password { argument :password, :string, sensitive?: true }
        action :greet, :string {
            argument :private_name, :string, public?: false
            run |input, _| Ok(input.get_argument("private_name"))
        }
    }
}
resource! {
    pub Token, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :text, :string }
    relationships { belongs_to :account, Account }
}

#[test]
fn public_and_private_fields() {
    let account = Account::resource();
    let public: Vec<_> = account.public_attributes().map(|a| a.name.to_string()).collect();
    assert_eq!(public, ["id", "public_title", "email"]);
    assert!(account.public_aggregates().next().is_none());
    assert!(account.public_relationships().next().is_none());
    // It makes no difference for code.
    let record = create(Account, map! { note: "private" });
    assert_eq!(ash::read(Account, ()).unwrap()[0]["note"], "private".into());
    let query = Query::new(account).filter(expr!(note == "private"));
    assert_eq!(read(query, "id"), [record["id"].clone()]);
    // But it does for input.
    assert!(!Query::new(account).filter_input(map! { note: "private" }).valid);
    assert!(!Query::new(account).sort_input("title_length").valid);
    assert!(Query::new(account).filter_input(map! { email: "x" }).valid);
}

#[test]
fn public_and_private_arguments() {
    let resource = Account::resource();
    let action = resource.action("create_with_private_argument").unwrap();
    assert!(!action.argument("private_name").unwrap().public);
    assert!(resource.action("register").unwrap().argument("plan").unwrap().public);

    let changeset = |input: Map, opts: Opts| {
        Changeset::for_create(Account, "create_with_private_argument", input, opts)
    };
    let given = changeset(map! { public_title: "title", private_name: "private" }, Opts::new());
    assert_eq!(given.fetch_argument("private_name"), None);
    assert_eq!(ash::create(given, ()).unwrap()["note"], Value::Nil);

    let opts = opts! { private_arguments: map! { private_name: "private" } };
    let account = ash::create(changeset(map! { public_title: "title" }, opts), ()).unwrap();
    assert_eq!(account["note"], "private".into());
    let changeset = Changeset::new(resource).set_argument("private_name", "early");
    let changeset = Changeset::for_create(changeset, "create_with_private_argument", (), ());
    assert_eq!(ash::create(changeset, ()).unwrap()["note"], "early".into());

    let query = Query::new(resource).for_read("by_note", map! { note: "private" }, ());
    assert_eq!(query.fetch_argument("note"), None);
    let query = Query::new(resource).set_argument("note", "private").for_read("by_note", (), ());
    assert_eq!(read(query, "public_title"), texts(["title"]));

    let input = ActionInput::for_action(Account, "greet", map! { private_name: "x" }, ());
    assert_eq!(input.fetch_argument("private_name"), None);
    let input = ActionInput::for_action(Account, "greet", (), ());
    let input = input.set_private_argument("private_name", "x");
    assert_eq!(ash::run_action(input, ()).unwrap(), "x".into());
}

#[test]
fn sensitive_values_are_not_shown() {
    let account = create(Account, map! { email: "Me@Example.com", public_title: "title" });
    create(Token, map! { text: "token", account_id: account["id"].clone() });
    let load = ["lowercase", "first_token", "token_count"];
    let account = ash::load(account, load, ()).unwrap();
    assert_eq!(account["lowercase"], "me@example.com".into());
    assert_eq!(account["first_token"], "token".into());
    let text = format!("{account:?}");
    assert!(text.contains("title") && text.contains("token_count: 1"), "{text}");
    for hidden in ["email", "example", "Example", "lowercase", "first_token"] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }

    let input = map! { password: "secret", plan: "free" };
    let changeset = Changeset::for_create(Account, "register", input, ());
    let text = format!("{changeset:?}");
    assert!(text.contains(r#"password: "**redacted**""#) && text.contains("free"), "{text}");
    assert!(!text.contains("secret"), "{text}");

    let query = Query::new(Account::resource())
        .filter(expr!(email == "me@example.com" and public_title == "title"))
        .for_read("by_password", map! { password: "secret" }, ());
    let text = format!("{query:?}");
    assert!(text.contains(r#"email == "**redacted**""#), "{text}");
    assert!(text.contains(r#"public_title == "title""#), "{text}");
    assert!(text.contains(r#"password: "**redacted**""#), "{text}");
    assert!(!text.contains("secret") && !text.contains("example.com"), "{text}");
}
