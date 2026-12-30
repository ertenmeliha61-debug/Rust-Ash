//! What the definitions of resources mean for their tables.

use super::*;
use ash_postgres::{CreateTable, Postgres};

/// `CreateTable` and a migration have to make the same table. Errors are recognized by the names of
/// its indexes and constraints.
#[test]
fn migrations_make_the_same_tables_as_the_helper() {
    let Some(place) = Place::new("mig_same") else { return };
    enum_type! { pub Mood { :happy, :sad } }
    resource! {
        pub Everything, domain: Shapes, data_layer: Postgres;
        postgres { table "every \"thing\""  repo :mig_same  identity_index_names [by_code: "the code"] }
        resource { base_filter expr(mood != :"it's gone\\") }
        attributes {
            integer_primary_key :id
            attribute :string, :string, allow_nil?: false
            attribute :mail, :ci_string
            attribute :code, :string, source: :"the \"code\""
            attribute :mood, Mood
            attribute :integer, :integer
            attribute :float, :float
            attribute :decimal, :decimal
            attribute :boolean, :boolean
            attribute :uuid, :uuid
            attribute :binary, :binary
            attribute :date, :date
            attribute :time, :time
            attribute :time_usec, :time_usec
            attribute :naive, :naive_datetime
            attribute :at, :utc_datetime
            attribute :at_usec, :utc_datetime_usec
            attribute :duration, :duration
            attribute :map, :map
            attribute :tags, {:array, :string}
            attribute :mails, {:array, :ci_string}
            attribute :maps, {:array, :map}
            attribute :times, {:array, :utc_datetime}
        }
        identities {
            identity :by_code, [:code]
            identity :by_mail, [:mail, :uuid] {
                where expr(integer > 5 and at > ~U[2024-01-01 10:00:00Z] and code != "$1" and float < 1.5)
            }
        }
        actions { defaults [:read] }
    }
    resource! {
        pub Long, domain: Shapes, data_layer: Postgres;
        postgres { table "a_table_with_a_name_that_is_nearly_too_long_for_postgresql_abc"  repo :mig_same }
        attributes {
            uuid_primary_key :first
            attribute :second, :uuid, primary_key?: true, allow_nil?: false
            attribute :a_column_with_a_name_that_is_much_too_long_for_the_names_of_postgresql, :string
        }
        identities { identity :long, [:a_column_with_a_name_that_is_much_too_long_for_the_names_of_postgresql] }
        actions { defaults [:read] }
    }
    resource! {
        pub Tenants, domain: Shapes, data_layer: Postgres;
        postgres { table "tenants"  repo :mig_same }
        multitenancy { strategy :attribute  attribute :org }
        attributes { uuid_primary_key :id  attribute :org, :string  attribute :name, :string  attribute :slug, :string }
        identities { identity :name, [:name]  identity :slug, [:slug], all_tenants?: true }
        actions { defaults [:read] }
    }
    resource! {
        pub Keyless, domain: Shapes, data_layer: Postgres;
        resource { require_primary_key? false }
        postgres { table "keyless"  repo :mig_same }
        attributes { attribute :name, :string }
        actions { defaults [:read] }
    }
    let resources: [Resource; 4] = [Everything.into(), Long.into(), Tenants.into(), Keyless.into()];
    for resource in resources {
        CreateTable::new(resource).run().unwrap();
    }
    let created = place.catalog();
    for resource in resources {
        Postgres::drop_table(resource).unwrap();
    }
    assert_eq!(place.catalog(), Vec::<String>::new());
    let [up, _] = place.change_to(&resources);
    // Defaults are the only thing that `CreateTable` leaves out here.
    let without_default = |line: &String| match line.starts_with("column") {
        true => line.split(", default:").next().unwrap_or_default().to_owned(),
        false => line.clone(),
    };
    let catalog = |lines: Vec<String>| lines.iter().map(without_default).collect::<Vec<_>>();
    assert_same(&catalog(place.catalog()), &catalog(created), "made by a migration");
    // Also in the order of their columns.
    let statements = CreateTable::new(Tenants).statements().unwrap();
    let plain = up.replace(" DEFAULT gen_random_uuid()", "");
    for statement in statements {
        assert_contains(&plain, &[&format!("{statement};")]);
    }
}

#[test]
fn nils_that_are_not_distinct() {
    let Some(place) = Place::new("mig_nils") else { return };
    if support::server_version() < 15 {
        return;
    }
    resource! {
        pub Nils, domain: Shapes, data_layer: Postgres;
        postgres { table "nils"  repo :mig_nils }
        attributes { uuid_primary_key :id  attribute :number, :integer }
        identities { identity :number, [:number], nils_distinct?: false }
        actions { defaults [:read] }
    }
    CreateTable::new(Nils).run().unwrap();
    let created =
        place.texts("SELECT indexdef FROM pg_indexes WHERE tablename = 'nils' ORDER BY 1");
    Postgres::drop_table(Nils).unwrap();
    place.change_to(&[Nils.into()]);
    let query = "SELECT indexdef FROM pg_indexes WHERE tablename = 'nils' ORDER BY 1";
    assert_eq!(place.texts(query), created);
    assert_contains(&created.join("\n"), &["NULLS NOT DISTINCT"]);
}

#[test]
fn defaults_of_the_database() {
    let Some(place) = Place::new("mig_defaults") else { return };
    resource! {
        pub Line, embedded: true, name: "migrations::Line";
        attributes { attribute :amount, :decimal, public?: true }
    }
    resource! {
        pub Defaults, domain: Shapes, data_layer: Postgres;
        postgres { table "defaults"  repo :mig_defaults }
        attributes {
            uuid_primary_key :id
            uuid_v7_primary_key :other
            attribute :name, :string, default: "it's \\ $1", allow_nil?: false
            attribute :state, :atom, default: :new
            attribute :count, :integer, default: -5
            attribute :price, :decimal, default: "1.50"
            attribute :flag, :boolean, default: false
            attribute :tags, {:array, :string}, default: ["a", "b, \"c\""]
            attribute :line, Line, default: (map! { amount: "2.5" })
            attribute :nothing, :string, default: nil
            attribute :computed, :string, default: || "x"
            create_timestamp :inserted_at
        }
        actions { defaults [:read, create: []] }
    }
    let [up, _] = place.change_to(&[Defaults.into()]);
    assert_contains(
        &up,
        &[
            r#""id" uuid DEFAULT gen_random_uuid() NOT NULL,"#,
            // PostgreSQL only has a function for these from version 18 on.
            r#""other" uuid NOT NULL,"#,
            r#""nothing" text,"#,
            r#""computed" text,"#,
            r#""inserted_at" timestamp DEFAULT (now() AT TIME ZONE 'utc') NOT NULL,"#,
        ],
    );
    // The database has to come to the same values as Ash.
    let by_ash = ash::create_input(Defaults, map! {}, ()).unwrap();
    place.execute(
        "DELETE FROM defaults; INSERT INTO defaults (other, nothing) VALUES (gen_random_uuid(), '');
         UPDATE defaults SET nothing = NULL",
    );
    let by_database = ash::read(Defaults, ()).unwrap().into_records().remove(0);
    for field in ["name", "state", "count", "price", "flag", "tags", "line", "nothing"] {
        assert_eq!(by_database[field], by_ash[field], "{field}");
    }
    let since = "SELECT (now() AT TIME ZONE 'utc' - inserted_at < '1 minute')::text FROM defaults";
    assert_eq!(place.texts(since), ["true"]);
}

/// A shorter way to define what tests change.
macro_rules! table {
    ($name:ident, $repo:ident, $table:literal, { $($postgres:tt)* }, { $($attributes:tt)* } $($rest:tt)*) => {
        resource! {
            pub $name, domain: Shapes, data_layer: ash_postgres::Postgres;
            postgres { table $table  repo :$repo  $($postgres)* }
            attributes { $($attributes)* }
            $($rest)*
            actions { defaults [:read, :destroy, create: :*, update: :*] }
        }
    };
}
pub(super) use table;

#[test]
fn what_the_database_has_to_generate_is_not_forgotten() {
    table!(Before, generated_elsewhere, "posts", {}, { uuid_primary_key :id });
    table!(After, generated_elsewhere, "posts", {}, {
        uuid_primary_key :id, generated?: true
        attribute :number, :integer, generated?: true
        attribute :at, :utc_datetime, generated?: true
    });
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("migrations/generated_elsewhere");
    _ = std::fs::remove_dir_all(&directory);
    let codegen = Codegen::new(&directory).name("x");
    let generate = |resource: Resource| {
        let changes = codegen.generate(&[domain(&[resource])]).unwrap();
        changes.write().unwrap();
        (changes.files().next().map(|(_, up)| up.to_owned()), changes.notes().to_vec())
    };
    assert!(generate(Before.into()).1.is_empty());
    let (up, notes) = generate(After.into());
    let what = "the column posts.at, which has `generated? true`";
    assert_contains(&up.unwrap(), &[&format!("-- Nothing generates {what}. Add a default")]);
    assert_eq!(notes, [format!("Nothing in the migration generates {what}.")]);
    assert_eq!(generate(After.into()), (None, vec![]));
}

#[test]
fn resources_can_share_a_table() {
    let Some(place) = Place::new("mig_shared") else { return };
    table!(Author, mig_shared, "authors", {}, { uuid_primary_key :id });
    table!(Post, mig_shared, "posts", { references [author: [on_delete: :delete]] }, {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false
        attribute :state, :atom, default: :draft
        attribute :kind, :atom, default: :post, allow_nil?: false
        attribute :views, :integer, default: 0, allow_nil?: false
    } relationships { belongs_to :author, Author } identities { identity :title, [:title] });
    // Adds rows without a title.
    table!(Page, mig_shared, "posts", {}, {
        uuid_primary_key :id
        attribute :body, :string, allow_nil?: false
        attribute :kind, :atom, default: :page, allow_nil?: false
    } relationships { belongs_to :author, Author });
    // Only reads, so that it does not matter what it does not know.
    resource! {
        pub Summary, domain: Shapes, data_layer: Postgres;
        postgres { table "posts"  repo :mig_shared }
        attributes { uuid_primary_key :id  attribute :state, :atom, default: :draft }
        actions { defaults [:read] }
    }
    let [up, _] = place.change_to(&[Author.into(), Post.into(), Page.into(), Summary.into()]);
    assert_contains(
        &up,
        &[
            "\"title\" text,\n",
            "\"state\" text DEFAULT 'draft'::text,\n",
            // Depends on the resource.
            "\"kind\" text NOT NULL,\n",
            "\"views\" bigint DEFAULT '0'::bigint NOT NULL,\n",
            "\"author_id\" uuid,\n",
            "\"body\" text,\n",
            "REFERENCES \"authors\" (\"id\") ON DELETE CASCADE;",
        ],
    );
    assert_eq!(up.matches("CREATE TABLE \"posts\"").count(), 1);
    assert_eq!(up.matches("FOREIGN KEY").count(), 1);
    ash::create_input(Page, map! { body: "b" }, opts! { authorize: false }).unwrap_err();
}

#[test]
fn contradictions_are_errors() {
    table!(Author, contradictions, "authors", {}, { uuid_primary_key :id });
    table!(Other, contradictions, "others", {}, { uuid_primary_key :id });
    table!(One, contradictions, "posts", { references [author: [on_delete: :delete]] }, {
        uuid_primary_key :id
        attribute :number, :integer
        attribute :at, :utc_datetime
    } identities { identity :number, [:number] } relationships { belongs_to :author, Author });
    table!(Two, contradictions, "posts", { references [author: [on_delete: :nilify]] }, {
        uuid_primary_key :id
        attribute :other, :uuid, primary_key?: true, allow_nil?: false
        attribute :number, :string
        attribute :at, :utc_datetime_usec
    } identities { identity :number, [:number, :at] } relationships { belongs_to :author, Author });
    table!(Three, contradictions, "posts", { references [author: [ignore?: true]] }, {
        uuid_primary_key :id
    } relationships { belongs_to :author, Author });
    table!(Four, contradictions, "posts", {}, { uuid_primary_key :id }
        relationships { belongs_to :author, Other });
    let problems = |resources: &[Resource]| {
        let resources = [&[Author.into(), Other.into()], resources].concat();
        Codegen::new("nowhere").name("x").generate(&[domain(&resources)]).unwrap_err().to_string()
    };
    assert_contains(
        &problems(&[One.into(), Two.into()]),
        &[
            "definitions::One and suite::migrations::definitions::Two",
            "share the table posts, but the type of the column number is bigint in one and text in \
             the other",
            "the type of the column at is timestamp(0) in one and timestamp in the other",
            "their primary keys differ",
            "different identities with the index posts_number_index. Give one of them another name",
            "two different foreign keys of the column author_id",
        ],
    );
    let ignored = "the foreign key of the column author_id is not ignored everywhere";
    assert_contains(&problems(&[One.into(), Three.into()]), &[ignored]);
    let different = "two different foreign keys of the column author_id";
    assert_contains(&problems(&[One.into(), Four.into()]), &[different]);
}

#[test]
fn what_postgresql_would_refuse_is_an_error() {
    table!(Author, refused, "authors", {}, {
        uuid_primary_key :id
        attribute :name, :string
        attribute :mail, :string
    } identities { identity :mail, [:mail] { where expr(name != "x") } });
    table!(Untyped, refused, "a", {}, { uuid_primary_key :id  attribute :author_id, :integer }
        relationships { belongs_to :author, Author, define_attribute?: false });
    table!(NoKey, refused, "b", {}, { uuid_primary_key :id }
        relationships { belongs_to :author, Author, destination_attribute: :mail, attribute_type: :string });
    table!(Nilify, refused, "c", { references [author: [on_delete: :nilify]] }, { uuid_primary_key :id }
        relationships { belongs_to :author, Author, allow_nil?: false });
    table!(Names, refused, "d", { identity_index_names [one: "authors", two: "d_pkey"] }, {
        uuid_primary_key :id
        attribute :one, :string
        attribute :two, :string
    } identities { identity :one, [:one]  identity :two, [:two] });
    table!(Columns, refused, "e", {}, {
        uuid_primary_key :id
        attribute :one, :string, source: :x
        attribute :two, :string, source: :x
    });
    table!(Clock, refused, "f", {}, { uuid_primary_key :id  attribute :at, :utc_datetime }
        identities { identity :at, [:at] { where expr(at > ago(1, :day)) } });
    let problem = |resources: &[Resource]| {
        Codegen::new("nowhere").name("x").generate(&[domain(resources)]).unwrap_err().to_string()
    };
    let author: Resource = Author.into();
    assert_contains(
        &problem(&[author, Untyped.into()]),
        &["a.author_id refers to authors.id, but one is a bigint and the other a uuid"],
    );
    assert_contains(
        &problem(&[author, NoKey.into()]),
        &["b.author_id refers to authors.mail, which is neither", "ignore?: true"],
    );
    assert_contains(&problem(&[author, Nilify.into()]), &["author_id of c can not use `:nilify`"]);
    assert_contains(
        &problem(&[author, Names.into()]),
        &[
            "the table authors and an index of d have the same name, authors",
            "an index of d and an index of d have the same name, d_pkey",
        ],
    );
    assert_contains(&problem(&[Columns.into()]), &["Another attribute has the column x as well"]);
    assert_contains(&problem(&[Clock.into()]), &["can not depend on the current time"]);
    // Without its resource, nobody would create the other table.
    assert_contains(
        &problem(&[NoKey.into()]),
        &["the resource of this table is in none of the domains"],
    );

    table!(Typo, refused, "g", { references [autor: [on_delete: :delete]] }, { uuid_primary_key :id }
        relationships { belongs_to :author, Author });
    let error = Resource::from(Typo).verify().unwrap_err().to_string();
    assert_contains(&error, &["`autor` is not a `belongs_to` relationship"]);
}
