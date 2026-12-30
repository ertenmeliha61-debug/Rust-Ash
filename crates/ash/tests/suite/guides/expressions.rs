//! `documentation/topics/reference/expressions.md`

use super::*;
use ash::UtcDateTime;
use ash::error::ErrorKind::InvalidAttribute;
use jiff::SignedDuration;

resource! {
    pub Employee, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :first_name, :string
        attribute :last_name, :string
        attribute :manual_identifier, :string
        attribute :employee_id, :string
        attribute :location_code, :string
        attribute :role, :atom
        attribute :status, :atom
        attribute :severity_threshold, :integer
        attribute :address, :map
        attribute :score, :integer
        attribute :active, :boolean
    }
    relationships {
        belongs_to :manager, Employee
        has_many :answers, Answer
        has_many :open_tickets, Ticket { filter expr(status == :open) }
        has_many :relevant_tickets, Ticket {
            no_attributes? true
            // There is no matching source_attribute and destination_attribute on this relationship
            filter expr(status == :open and severity >= parent(severity_threshold))
        }
    }
    aggregates {
        count :count_of_relevant_tickets, :open_tickets {
            filter expr(status == :open and severity >= parent(severity_threshold))
        }
    }
    calculations {
        calculate :identifier, :string,
            expr(manual_identifier || employee_id <> " " <> location_code)
        calculate :full_name, :string, expr(first_name <> ^arg(:delimiter) <> last_name) {
            argument :delimiter, :string, default: " ", constraints: [trim?: false]
        }
        calculate :interpolated, :string, expr("#{first_name} #{last_name}: #{score}")
        calculate :grade, :decimal, expr(
            count(answers, query: [filter: expr(correct == true)]) /
            count(answers, query: [filter: expr(correct == false)])
        )
        calculate :matching_profiles, :integer,
            expr(count(Profile, filter: expr(name == parent(first_name))))
        calculate :latest_report, :string,
            expr(first(Report,
                field: :title,
                query: [
                    filter: expr(author_name == parent(first_name)),
                    sort: [inserted_at: :desc]
                ]
            ))
        calculate :stats, :map, expr(%{
            profile_count: count(Profile, filter: expr(name == parent(first_name))),
            total_score: sum(Report,
                field: :score, query: [filter: expr(author_name == parent(first_name))]),
            has_active_profile: exists(Profile, active == true and name == parent(first_name)),
            has_recent_reports: exists(Report,
                author_name == parent(first_name) and inserted_at > ago(1, :week))
        })
        calculate :user_order, :integer, expr(
            cond {
                role == :principal -> 1
                role == :teacher -> 2
                role == :student -> 3
            }
        )
        calculate :status_label, :string, expr(
            cond {
                status == :active => "Active",
                status == :inactive => "Inactive",
                true => error(AssumptionFailed, %{
                    message: "Unexpected status value: %{status}",
                    vars: %{status: status}
                })
            }
        )
    }
}
resource! {
    pub Answer, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :correct, :boolean }
    relationships { belongs_to :employee, Employee }
}
resource! {
    pub Ticket, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :status, :atom
        attribute :severity, :integer
    }
    relationships { belongs_to :employee, Employee }
}
resource! {
    pub Profile, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :active, :boolean, default: true
        attribute :age, :integer
    }
}
resource! {
    pub Report, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string
        attribute :author_name, :string
        attribute :score, :integer
        attribute :inserted_at, :utc_datetime
    }
}

fn employees() -> Query {
    Query::new(Employee::resource())
}
fn names(filter: Expr) -> Vec<Value> {
    read_sorted(employees().filter(filter), "first_name")
}
fn eval(expr: Expr) -> Value {
    ash::eval(&expr, &Default::default()).unwrap()
}

#[test]
fn values() {
    let (x, y) = (1, 2);
    assert_eq!(eval(expr!(1 + 2)), 3.into());
    assert_eq!(eval(expr!(^x + ^y)), 3.into());
    // A `nil` spreads, and atoms compare like strings
    assert_eq!(eval(expr!(1 + nil)), Value::Nil);
    assert_eq!(eval(expr!(not nil)), Value::Nil);
    assert_eq!(eval(expr!(:foo == "foo")), true.into());
    assert_eq!(eval(expr!(nil || 2)), 2.into());
    assert_eq!(eval(expr!(1 && 2)), 2.into());
}
#[test]
fn functions() {
    let value = Value::from(map! { foo: map! { ("bar"): 1 } });
    let datetime = UtcDateTime::now();
    let day = ash::value::Duration::of(1, "day").unwrap();
    for (expr, expected) in [
        (expr!(if true { 1 } else { 2 }), Value::from(1)),
        (expr!(if(false, do: 1, else: 2)), 2.into()),
        (expr!(is_nil(nil)), true.into()),
        (expr!(get_path(^value, ["foo", "bar"])), 1.into()),
        (expr!((^value)[:foo]["bar"]), 1.into()),
        (expr!(contains("fred", "red")), true.into()),
        (expr!(length([:foo, :bar])), 2.into()),
        (expr!(type("1", :integer)), 1.into()),
        (expr!(string_downcase("FRED")), "fred".into()),
        (expr!(string_join(["a", nil, "b"])), "ab".into()),
        (expr!(string_join(["a", nil, "b"], ", ")), "a, b".into()),
        (expr!(string_position("fred", "red")), 1.into()),
        (expr!(string_split("a b")), list!["a", "b"]),
        (expr!(string_split("a,b", ",")), list!["a", "b"]),
        (expr!(string_split(",a,b,", ",", trim?: true)), list!["a", "b"]),
        (expr!(string_length("fred")), 4.into()),
        (expr!(string_trim(" fred ")), "fred".into()),
        (expr!(at([1, 2], 1)), 2.into()),
        (expr!(round(1.6)), 2.0.into()),
        (expr!(round(1.1234, 3)), 1.123.into()),
        (expr!(round(1.12, 3)), 1.12.into()),
        (expr!(datetime_add(^datetime, 1, :day) == datetime_add(^datetime, ^day)), true.into()),
        (expr!(date_add(~D[2024-01-31], 3, :day)), eval(expr!(~D[2024-02-03]))),
        (expr!(date_add(~D[2024-01-31], ^day)), eval(expr!(~D[2024-02-01]))),
        (expr!(start_of_day(~D[2024-01-31])), eval(expr!(~U[2024-01-31 00:00:00Z]))),
        (expr!(ago(7, :day) < now() and from_now(^day) > now()), true.into()),
        (expr!(start_of_day(today()) <= now()), true.into()),
        (expr!(lazy(|| 1 + 1)), 2.into()),
    ] {
        assert_eq!(eval(expr.clone()), expected, "{expr:?}");
    }
    // Case insensitive or not, `string_downcase` and others can be piped
    assert_eq!(eval(expr!(" Fred " |> string_trim() |> string_downcase())), "fred".into());
}
#[test]
fn operators() {
    create(Employee, map! { employee_id: "7", location_code: "DE" });
    assert_eq!(only(Employee, "identifier")["identifier"], "7 DE".into());
    create(Employee, map! { first_name: "x", manual_identifier: "me", employee_id: "7" });
    let query = employees().filter(expr!(first_name == "x")).load("identifier");
    assert_eq!(read(query, "identifier"), texts(["me"]));
}
#[test]
fn inline_aggregates() {
    let employee = create(Employee, map! { first_name: "fred" });
    for correct in [true, true, true, false, false] {
        create(Answer, map! { employee_id: employee["id"].clone(), correct: correct });
    }
    create(Profile, map! { name: "fred" });
    create(Profile, map! { name: "george" });
    let now = UtcDateTime::now();
    for (title, author, score, age) in [
        ("old", "fred", 2, SignedDuration::from_hours(720)),
        ("new", "fred", 3, SignedDuration::from_hours(24)),
        ("other", "george", 5, SignedDuration::ZERO),
    ] {
        let input = map! {
            title: title, author_name: author, score: score, inserted_at: now - age
        };
        create(Report, input);
    }
    let employee = only(Employee, ["grade", "matching_profiles", "latest_report", "stats"]);
    assert_eq!(employee["grade"], eval(expr!(type(1.5, :decimal))));
    assert_eq!(employee["matching_profiles"], 1.into());
    assert_eq!(employee["latest_report"], "new".into());
    let stats = map! {
        profile_count: 1, total_score: 5, has_active_profile: true, has_recent_reports: true
    };
    assert_eq!(employee["stats"], stats.into());
}
#[test]
fn conditions() {
    for (name, role) in [("c", "student"), ("a", "principal"), ("b", "teacher"), ("d", "cook")] {
        create(Employee, map! { first_name: name, role: Atom::new(role) });
    }
    assert_eq!(read(employees().sort("user_order"), "first_name"), texts(["a", "b", "c", "d"]));
}
#[test]
fn errors() {
    create(Employee, map! { status: atom!("active") });
    assert_eq!(only(Employee, "status_label")["status_label"], "Active".into());
    create(Employee, map! { status: atom!("gone") });
    let error = ash::read(employees().load("status_label"), ()).unwrap_err();
    assert!(error.to_string().contains("Unexpected status value: :gone"), "{error}");

    let max = 10;
    let error = expr!(error(InvalidChanges, %{
        message: "must be less than or equal to %{max}",
        vars: %{max: ^max}
    }));
    let error = ash::eval(&error, &Default::default()).unwrap_err();
    assert_eq!(error.message_text(), "must be less than or equal to 10");
}
#[test]
fn errors_in_atomic_updates() {
    resource! {
        pub Scored, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :score, :integer, public?: true
            attribute :status, :atom
        }
        actions {
            defaults [:read, create: :*]
            update :update {
                primary? true
                accept [:score]
                change atomic_update(:status, expr(
                    if ^atomic_ref(:score) > 100 {
                        error(^InvalidAttribute, %{
                            field: :score,
                            value: ^atomic_ref(:score),
                            message: "score cannot exceed 100"
                        })
                    } else {
                        :valid
                    }
                ))
            }
        }
    }
    let scored = create(Scored, map! { score: 1 });
    let updated = ash::update_input(&scored, map! { score: 100 }, ()).unwrap();
    assert_eq!(updated["status"], atom!("valid").into());
    let error = ash::update_input(&scored, map! { score: 101 }, ()).unwrap_err();
    let error = error.find(ErrorKind::InvalidAttribute).expect("the score is invalid");
    assert_eq!(error.get_field(), Some(atom!("score")));
    assert!(error.message_text().contains("score cannot exceed 100"), "{error}");
}
#[test]
fn templates() {
    let key = atom!("first_name");
    let boss = create(Employee, map! { first_name: "boss", severity_threshold: 1 });
    create(Employee, map! { first_name: "fred", manager_id: boss["id"].clone() });
    assert_eq!(names(expr!(^ref(key) == "boss")), texts(["boss"]));
    assert_eq!(names(expr!(^ref([:manager], key) == "boss")), texts(["fred"]));
    let path = vec![atom!("manager")];
    assert_eq!(names(expr!(^ref(path, :first_name) == "boss")), texts(["fred"]));
    let opts = ash::expr::TemplateOpts {
        actor: Some(&map! { key: 1, key1: map! { key2: 2 } }.into()),
        args: Some(&map! { arg_name: 3 }),
        context: Some(&map! { key: 4, key1: map! { key2: 5 } }),
        ..Default::default()
    };
    let template = expr!([
        ^actor(:key), ^actor([:key1, :key2]), ^arg(:arg_name), ^context(:key),
        ^context([:key1, :key2])
    ]);
    let filled = ash::expr::fill_template(&template, &opts).unwrap();
    assert_eq!(filled.to_value(), Some(list![1, 2, 3, 4, 5]));
}
#[test]
fn exists() {
    let fred = create(Employee, map! { first_name: "fred", severity_threshold: 3, active: true });
    let id = || fred["id"].clone();
    create(Employee, map! { first_name: "junior", manager_id: id(), active: false });
    for (status, severity) in [("open", 5), ("open", 1), ("closed", 9)] {
        let status = Atom::new(status);
        create(Ticket, map! { status: status, severity: severity, employee_id: id() });
    }
    create(Profile, map! { name: "fred", age: 30 });
    create(Report, map! { author_name: "junior" });

    // About a single ticket, or about one ticket each
    assert_eq!(names(expr!(open_tickets.severity > 4 and open_tickets.severity < 2)), []);
    let query = employees()
        .filter(expr!(exists(open_tickets, severity > 4)))
        .filter(expr!(exists(open_tickets, severity < 2)));
    assert_eq!(read(query, "first_name"), texts(["fred"]));

    let above = expr!(exists(open_tickets, severity >= parent(severity_threshold)));
    assert_eq!(names(above), texts(["fred"]));
    let at_path = expr!(manager.exists(open_tickets, severity == 5) and manager.active);
    assert_eq!(names(at_path), texts(["junior"]));
    assert_eq!(names(expr!(exists(Profile, name == parent(first_name)))), texts(["fred"]));
    let reports = expr!(exists(Report, author_name == parent(first_name)));
    assert_eq!(names(reports), texts(["junior"]));
    assert_eq!(names(expr!(exists(Profile, active == true and age > 25))).len(), 2);
    let combined = expr!(active == true and exists(Profile, name == parent(first_name)));
    assert_eq!(names(combined), texts(["fred"]));

    let load = ["relevant_tickets", "count_of_relevant_tickets"];
    let fred = ash::load(fred, load, ()).unwrap();
    assert_eq!(fred.related_list("relevant_tickets").len(), 1);
    assert_eq!(fred["count_of_relevant_tickets"], 1.into());
}
#[test]
fn calculations() {
    let hob = create(Employee, map! { first_name: "Hob", last_name: "Goblin", score: 1 });
    create(Employee, map! { first_name: "Ann", last_name: "Other" });
    assert_eq!(names(expr!(full_name == "Hob Goblin")), texts(["Hob"]));
    assert_eq!(names(expr!(full_name(delimiter: "~") == "Hob~Goblin")), texts(["Hob"]));
    let sorted = employees().load("full_name").sort("full_name");
    assert_eq!(read(sorted, "full_name"), texts(["Ann Other", "Hob Goblin"]));
    // Runs in memory, with what the record holds
    let renamed = hob.with("first_name", "Rob");
    let renamed = ash::load(renamed, "full_name", opts! { reuse_values: true }).unwrap();
    assert_eq!(renamed["full_name"], "Rob Goblin".into());
    let interpolated = employees().filter(expr!(score == 1)).load("interpolated");
    assert_eq!(read(interpolated, "interpolated"), texts(["Hob Goblin: 1"]));
}
#[test]
fn fragments() {
    fn add(args: &[Value]) -> Value {
        args.iter().filter_map(Value::as_int).sum::<i128>().into()
    }
    create(Employee, map! { first_name: "fred", score: 1, severity_threshold: 2 });
    let sum = expr!(fragment(add, score, severity_threshold) == 3);
    assert_eq!(names(sum), texts(["fred"]));
}

/// Sorting by the join rows of a many to many relationship.
#[test]
fn join_rows() {
    resource! {
        pub Article, domain: Guides, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id }
        relationships {
            many_to_many :tags, Tag {
                through ArticleTag
                join_relationship :article_tags
                sort [calc(parent(article_tags.position))]
            }
        }
    }
    resource! {
        pub Tag, domain: Guides, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    }
    resource! {
        pub ArticleTag, domain: Guides, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read] }
        attributes { attribute :position, :integer }
        relationships {
            belongs_to :article, Article, primary_key?: true, allow_nil?: false
            belongs_to :tag, Tag, primary_key?: true, allow_nil?: false
        }
    }
    let article = create(Article, map! {});
    let other = create(Article, map! {});
    for (name, position) in [("c", 3), ("a", 1), ("b", 2)] {
        let tag = create(Tag, map! { name: name });
        for (article, position) in [(&article, position), (&other, -position)] {
            create(
                ArticleTag,
                map! {
                    article_id: article["id"].clone(),
                    tag_id: tag["id"].clone(),
                    position: position,
                },
            );
        }
    }
    for (article, expected) in [(article, ["a", "b", "c"]), (other, ["c", "b", "a"])] {
        let article = ash::load(article, "tags", ()).unwrap();
        let names: Vec<Value> =
            article.related_list("tags").iter().map(|tag| tag["name"].clone()).collect();
        assert_eq!(names, texts(expected));
    }
}
