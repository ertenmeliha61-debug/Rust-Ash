//! Definitions before and after a change.

use super::definitions::table;
use super::*;
use ash_postgres::Postgres;

impl Place {
    pub fn database(&self) -> String {
        self.texts("SELECT current_database()::text").remove(0)
    }
    /// Migrates from one definition to the other, back, and there again, and compares the result with
    /// a database that never had anything else. Returns the statements of the change.
    #[track_caller]
    pub fn check(
        &self,
        before: &[Resource],
        after: &[Resource],
        decide: impl Fn(Codegen) -> Codegen,
    ) -> [String; 2] {
        self.change_to(before);
        let first = self.catalog();
        let texts = self.migrate(decide(self.codegen().name("change")), after);
        self.check_way_back(&first);
        let changed = self.catalog();
        let snapshots = self.snapshots();
        self.start_over();
        self.change_to(after);
        assert_same(&changed, &self.catalog(), "compared with a new database");
        assert_eq!(self.snapshots(), snapshots);
        texts
    }
    #[track_caller]
    pub fn start_over(&self) {
        self.migrator().tear_down(&self.database()).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(self.catalog(), Vec::<String>::new());
        std::fs::remove_dir_all(&self.directory).unwrap();
    }
    /// The snapshots, with their lines sorted, since the order of columns can differ.
    fn snapshots(&self) -> Vec<(String, Vec<String>)> {
        let directory = self.directory.join("snapshots").join(self.repo);
        let entries = std::fs::read_dir(directory).into_iter().flatten();
        let entries = entries.map(|entry| entry.unwrap().path());
        let read = |path: PathBuf| {
            let text = std::fs::read_to_string(&path).unwrap();
            let mut lines: Vec<String> =
                text.lines().map(|line| line.trim_end_matches(',').to_owned()).collect();
            lines.sort();
            (path.file_name().unwrap().to_string_lossy().into_owned(), lines)
        };
        let mut all: Vec<_> = entries.map(read).collect();
        all.sort();
        all
    }
}
fn as_it_is(codegen: Codegen) -> Codegen {
    codegen
}

#[test]
fn columns_are_added_changed_and_removed() {
    let Some(place) = Place::new("mig_columns") else { return };
    table!(Before, mig_columns, "posts", {}, {
        uuid_primary_key :id
        attribute :title, :string
        attribute :body, :string, allow_nil?: false
        attribute :count, :integer, default: 1
        attribute :at, :utc_datetime
        attribute :state, :atom, default: :new
    });
    table!(After, mig_columns, "posts", {}, {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false
        attribute :body, :string
        attribute :count, :string, default: "none"
        attribute :at, :utc_datetime_usec
        attribute :state, :atom, default: :old
    });
    let [up, _] = place.check(&[Before.into()], &[After.into()], as_it_is);
    assert_eq!(
        up,
        r#"-- Written by `cargo ash codegen`. Read it before it runs, and change what does not fit.

-- This fails when there are rows without a value. In that case, add before it:
--   UPDATE "posts" SET "title" = .. WHERE "title" IS NULL;
ALTER TABLE "posts" ALTER COLUMN "title" SET NOT NULL;

ALTER TABLE "posts" ALTER COLUMN "body" DROP NOT NULL;

ALTER TABLE "posts" ALTER COLUMN "count" DROP DEFAULT;

-- Converts all values from bigint to text, which locks the table meanwhile, and
-- fails for values that can not be converted. Change what is behind USING if they need
-- something else.
ALTER TABLE "posts" ALTER COLUMN "count" TYPE text USING "count"::text;

ALTER TABLE "posts" ALTER COLUMN "count" SET DEFAULT 'none'::text;

-- Converts all values from timestamp(0) to timestamp, which locks the table meanwhile, and
-- fails for values that can not be converted. Change what is behind USING if they need
-- something else.
ALTER TABLE "posts" ALTER COLUMN "at" TYPE timestamp USING "at"::timestamp;

ALTER TABLE "posts" ALTER COLUMN "state" SET DEFAULT 'old'::text;
"#
    );

    place.start_over();
    table!(More, mig_columns, "posts", {}, {
        uuid_primary_key :id
        attribute :title, :string
        attribute :body, :string, allow_nil?: false
        attribute :count, :integer, default: 1
        attribute :at, :utc_datetime
        attribute :state, :atom, default: :new
        attribute :slug, :string, allow_nil?: false
        attribute :rank, :integer, allow_nil?: false, default: 7
        attribute :number, :integer, generated?: true
    });
    let [up, down] = place.check(&[Before.into()], &[More.into()], as_it_is);
    assert_contains(
        &up,
        &[
            "-- This fails when there are rows, because nothing says what they have",
            "--   UPDATE \"posts\" SET \"slug\" = ..;\n",
            "ADD COLUMN \"rank\" bigint DEFAULT '7'::bigint NOT NULL;",
            "ADD COLUMN \"number\" bigint GENERATED BY DEFAULT AS IDENTITY NOT NULL;",
        ],
    );
    let dropped =
        "-- Deletes everything that is in the column.\nALTER TABLE \"posts\" DROP COLUMN \"slug\";";
    assert_contains(&down, &[dropped]);
}

#[test]
fn new_columns_fill_the_rows_that_exist() {
    let Some(place) = Place::new("mig_rows") else { return };
    table!(Before, mig_rows, "posts", {}, {
        uuid_primary_key :id
        attribute :rank, :integer, allow_nil?: false
    });
    table!(After, mig_rows, "posts", {}, {
        uuid_primary_key :id
        attribute :rank, :integer, generated?: true
        attribute :state, :atom, allow_nil?: false, default: :new
        attribute :number, :integer, generated?: true
    });
    place.change_to(&[Before.into()]);
    place.execute("INSERT INTO posts (rank) VALUES (5), (41)");
    place.change_to(&[After.into()]);
    let rows = "SELECT format('%s %s %s', rank, state, number > 0) FROM posts ORDER BY rank";
    assert_eq!(place.texts(rows), ["5 new t", "41 new t"]);
    // The database counts on from what is there.
    let created = ash::create_input(After, map! {}, ()).unwrap();
    assert_eq!((&created["rank"], &created["number"]), (&42.into(), &3.into()));
}

#[test]
fn renames_have_to_be_decided_and_keep_the_data() {
    let Some(place) = Place::new("mig_renames") else { return };
    table!(Author, mig_renames, "authors", {}, { uuid_primary_key :id });
    table!(Before, mig_renames, "posts", {}, {
        uuid_primary_key :id
        attribute :title, :string
        attribute :state, :atom, default: :"\"title\""
    }
    relationships { belongs_to :author, Author  belongs_to :parent, Before }
    identities {
        identity :title, [:title, :author_id] { where expr(title != "\"title\" isn't \\ it") }
        identity :state, [:state]
    });
    table!(After, mig_renames, "articles", {}, {
        uuid_primary_key :id
        attribute :head_line, :string
        attribute :state, :atom, default: :"\"title\""
    }
    relationships { belongs_to :writer, Author  belongs_to :parent, After }
    identities {
        identity :title, [:head_line, :writer_id] { where expr(head_line != "\"title\" isn't \\ it") }
        identity :state, [:state]
    });
    place.change_to(&[Author.into(), Before.into()]);
    place.execute(
        "INSERT INTO authors DEFAULT VALUES;
         INSERT INTO posts (title, author_id) SELECT 'Hello', id FROM authors",
    );
    let after: [Resource; 2] = [Author.into(), After.into()];
    let codegen = || place.codegen().name("rename");
    let error = |codegen: Codegen| {
        let error = codegen.generate(&[domain(&after)]).unwrap_err().to_string();
        assert!(!place.directory.join("rename").exists());
        error
    };
    assert_contains(&error(codegen()), &["  --rename-table posts:articles\n", "--no-renames"]);
    let undecided = error(codegen().rename_table("posts:articles"));
    assert_contains(
        &undecided,
        &["  --rename articles.title:head_line\n", "  --rename articles.author_id:writer_id\n"],
    );
    let wrong = codegen().rename_table("posts:articles").rename("posts.title:head_line");
    assert_contains(
        &error(wrong),
        &["`--rename posts.title:head_line` does not match", "articles.title:head_line"],
    );

    let decide = |codegen: Codegen| {
        let codegen = codegen.rename_table("posts:articles");
        codegen.rename("articles.title:head_line").rename("articles.author_id:writer_id")
    };
    let [up, down] = place.migrate(decide(codegen()), &after);
    // Nothing is made anew.
    let statements: Vec<&str> =
        up.lines().filter(|line| !line.is_empty() && !line.starts_with("--")).collect();
    assert_eq!(
        statements,
        [
            r#"ALTER TABLE "posts" RENAME TO "articles";"#,
            r#"ALTER INDEX "posts_pkey" RENAME TO "articles_pkey";"#,
            r#"ALTER INDEX "posts_state_index" RENAME TO "articles_state_index";"#,
            r#"ALTER INDEX "posts_title_index" RENAME TO "articles_title_index";"#,
            r#"ALTER TABLE "articles" RENAME COLUMN "title" TO "head_line";"#,
            r#"ALTER TABLE "articles" RENAME COLUMN "author_id" TO "writer_id";"#,
            r#"ALTER TABLE "articles" RENAME CONSTRAINT "posts_author_id_fkey" TO "articles_writer_id_fkey";"#,
            r#"ALTER TABLE "articles" RENAME CONSTRAINT "posts_parent_id_fkey" TO "articles_parent_id_fkey";"#,
        ]
    );
    assert_contains(&down, &[r#"ALTER TABLE "articles" RENAME TO "posts";"#]);
    let title = "SELECT head_line FROM articles JOIN authors ON authors.id = writer_id";
    assert_eq!(place.texts(title), ["Hello"]);
    assert!(!place.directory.join("snapshots/mig_renames/posts.json").exists());
    place.migrator().rollback(Rollback::Steps(1)).unwrap();
    assert_eq!(place.texts("SELECT title FROM posts"), ["Hello"]);

    place.start_over();
    place.check(&[Author.into(), Before.into()], &after, decide);
    place.start_over();
    // The other answer.
    let [up, _] = place.check(&[Author.into(), Before.into()], &after, Codegen::no_renames);
    assert_contains(
        &up,
        &["-- Deletes the table with everything that is in it.\nDROP TABLE \"posts\";"],
    );
}

#[test]
fn types_can_become_all_others() {
    let Some(place) = Place::new("mig_types") else { return };
    let types = [
        "string",
        "ci_string",
        "integer",
        "float",
        "decimal",
        "boolean",
        "uuid",
        "binary",
        "date",
        "time",
        "time_usec",
        "utc_datetime",
        "utc_datetime_usec",
        "duration",
        "map",
    ];
    let mut all: Vec<ash::TypeRef> = types.iter().map(|name| ash::TypeRef::from(*name)).collect();
    let lists = ["string", "ci_string", "integer", "map"];
    all.extend(lists.map(ash::TypeRef::array));
    // A table for each type, with a column for each type that it becomes.
    let resources = |name: &str, pick: fn(usize, usize) -> usize| -> Vec<Resource> {
        let table = |from: usize| {
            let name = format!("migrations::Types{name}{from}");
            let mut dsl = generated::resource_dsl(&name, &format!("types_{from}"), "mig_types");
            dsl.push(ash::resource::Attribute::uuid_primary_key("id"));
            for to in 0..all.len() {
                let type_ = all[pick(from, to)].clone();
                dsl.push(ash::resource::Attribute::new(format!("to_{to}").as_str(), type_));
            }
            dsl.build().unwrap()
        };
        (0..all.len()).map(table).collect()
    };
    let before = resources("Before", |from, _| from);
    place.check(&before, &resources("After", |_, to| to), as_it_is);
}

#[test]
fn values_are_converted_where_they_can_be() {
    let Some(place) = Place::new("mig_convert") else { return };
    table!(Before, mig_convert, "values", {}, {
        integer_primary_key :id
        attribute :text_number, :string
        attribute :number_text, :integer
        attribute :wide, :integer
        attribute :ci, :string
        attribute :json, :string
        attribute :id_text, :uuid
        attribute :day, :utc_datetime
    });
    table!(After, mig_convert, "values", {}, {
        integer_primary_key :id
        attribute :text_number, :integer
        attribute :number_text, :string
        attribute :wide, :decimal
        attribute :ci, :ci_string
        attribute :json, :map
        attribute :id_text, :string
        attribute :day, :date
    });
    place.change_to(&[Before.into()]);
    place.execute(
        r#"INSERT INTO values VALUES (1, '12', 13, 14, 'Ab', '{"a": 1}',
           '6b2f5a0e-93c3-4a6f-8a52-000000000001', '2024-05-06 07:08:09')"#,
    );
    place.change_to(&[After.into()]);
    let record = ash::read(After, ()).unwrap().into_records().remove(0);
    let day = chrono::NaiveDate::from_ymd_opt(2024, 5, 6).unwrap();
    assert_eq!((&record["text_number"], &record["number_text"]), (&12.into(), &"13".into()));
    assert_eq!((&record["day"], record["json"].field("a")), (&day.into(), 1.into()));
    assert_eq!(record["id_text"], "6b2f5a0e-93c3-4a6f-8a52-000000000001".into());
}

#[test]
fn foreign_keys_go_around_in_circles() {
    let Some(place) = Place::new("mig_circle") else { return };
    table!(A, mig_circle, "a", { references [b: [on_delete: :nilify, on_update: :update]] }, { uuid_primary_key :id }
        relationships { belongs_to :b, B  belongs_to :parent, A });
    table!(B, mig_circle, "b", { references [a: [on_delete: :restrict]] }, { uuid_primary_key :id }
        relationships { belongs_to :a, A });
    table!(Alone, mig_circle, "b", { references [a: [ignore?: true]] }, { uuid_primary_key :id }
        relationships { belongs_to :a, A });
    let [up, down] = place.check(&[], &[A.into(), B.into()], as_it_is);
    let position =
        |text: &str, part: &str| text.find(part).unwrap_or_else(|| panic!("{part}\n{text}"));
    assert!(position(&up, "CREATE TABLE \"b\"") < position(&up, "ADD CONSTRAINT \"a_b_id_fkey\""));
    assert_contains(
        &up,
        &["(\"id\") ON DELETE SET NULL ON UPDATE CASCADE;", "ON DELETE RESTRICT;"],
    );
    assert!(position(&down, "DROP CONSTRAINT \"a_b_id_fkey\"") < position(&down, "DROP TABLE"));
    // Goes together with its table.
    assert!(!down.contains("a_parent_id_fkey"));
    place.start_over();
    place.check(&[A.into(), B.into()], &[A.into(), Alone.into()], as_it_is);
    place.start_over();
    table!(Last, mig_circle, "last", {}, { uuid_primary_key :id });
    let last: Resource = Last.into();
    let [up, _] = place.check(&[A.into(), B.into(), last], &[last], as_it_is);
    assert_contains(&up, &["DROP TABLE \"a\";", "DROP TABLE \"b\";"]);
    // Without any resource, nobody knows whether the database still belongs to the application.
    let changes = place.codegen().name("x").generate(&[domain(&[])]).unwrap();
    assert!(changes.is_empty());
    assert_contains(&changes.notes().join("\n"), &["No resource belongs to the snapshots in"]);
}

#[test]
fn keys_that_others_refer_to_can_change() {
    let Some(place) = Place::new("mig_keys") else { return };
    table!(Author, mig_keys, "authors", {}, { uuid_primary_key :id  attribute :mail, :string }
        identities { identity :mail, [:mail] });
    table!(Post, mig_keys, "posts", {}, { uuid_primary_key :id }
    relationships {
        belongs_to :author, Author
        belongs_to :reader, Author, destination_attribute: :mail, attribute_type: :string
    });
    // Another primary key, so that an identity has to make the old one unique.
    table!(Composite, mig_keys, "authors", {}, {
        uuid_primary_key :id
        attribute :org, :string, primary_key?: true, allow_nil?: false
        attribute :mail, :string
    } identities { identity :id, [:id]  identity :mail, [:mail] });
    let first: [Resource; 2] = [Author.into(), Post.into()];
    let [up, _] = place.check(&first, &[Composite.into(), Post.into()], as_it_is);
    assert_contains(&up, &["ALTER TABLE \"posts\" DROP CONSTRAINT \"posts_author_id_fkey\";"]);
    assert!(!up.contains("posts_reader_id_fkey"));
    place.start_over();

    // The type of a key and of everything that refers to it.
    table!(Counted, mig_keys, "authors", {}, { integer_primary_key :id  attribute :mail, :ci_string }
        identities { identity :mail, [:mail] });
    table!(CountedPost, mig_keys, "posts", {}, { uuid_primary_key :id }
    relationships {
        belongs_to :author, Counted, attribute_type: :integer
        belongs_to :reader, Counted, destination_attribute: :mail, attribute_type: :ci_string
    });
    let second: [Resource; 2] = [Counted.into(), CountedPost.into()];
    let [up, down] = place.check(&first, &second, as_it_is);
    assert_contains(
        &up,
        &[
            "CREATE EXTENSION IF NOT EXISTS citext;",
            "USING \"id\"::text::bigint;",
            "SELECT setval(",
        ],
    );
    assert_contains(&down, &["DROP IDENTITY;", "-- The extension citext stays"]);
}

#[test]
fn identities_change() {
    let Some(place) = Place::new("mig_identities") else { return };
    table!(Before, mig_identities, "posts", { identity_index_names [d: "swapped", e: "names"] }, {
        uuid_primary_key :id
        attribute :a, :string
        attribute :b, :integer
        attribute :c, :integer
    } identities {
        identity :same, [:a, :b]
        identity :old_name, [:a, :c]
        identity :other_keys, [:b]
        identity :condition, [:c] { where expr(b > 1) }
        identity :dropped, [:c]
        identity :type_in_condition, [:a] { where expr(b == 3) }
        identity :d, [:a, :b, :c]
        identity :e, [:c, :b, :a]
    });
    table!(After, mig_identities, "posts", { identity_index_names [d: "names", e: "swapped"] }, {
        uuid_primary_key :id
        attribute :a, :string
        attribute :b, :decimal
        attribute :c, :integer
    } identities {
        identity :same, [:a, :b]
        identity :new_name, [:a, :c]
        identity :other_keys, [:b, :c]
        identity :condition, [:c] { where expr(b > 2) }
        identity :type_in_condition, [:a] { where expr(b == 3) }
        identity :d, [:a, :b, :c]
        identity :e, [:c, :b, :a]
    });
    let [up, _] = place.check(&[Before.into()], &[After.into()], as_it_is);
    assert_contains(
        &up,
        &["ALTER INDEX \"posts_old_name_index\" RENAME TO \"posts_new_name_index\";"],
    );
    assert!(!up.contains("posts_same_index"), "{up}");
}

#[test]
fn schemas_and_names_that_need_quotes() {
    let Some(place) = Place::new("mig_schemas") else { return };
    // Inside of other places, a schema of a definition has to have a fixed name.
    let mut client = support::client();
    client
        .batch_execute("DROP SCHEMA IF EXISTS \"ash_migrations %I's $ash$ \"\"x\"\"\" CASCADE")
        .unwrap();
    client.batch_execute("DROP SCHEMA IF EXISTS ash_migrations_fixed CASCADE").unwrap();
    macro_rules! posts {
        ($name:ident, $table:literal, { $($schema:tt)* }) => {
            table!($name, mig_schemas, $table, { $($schema)* }, {
                integer_primary_key :id
                attribute :"it's \"a\"\nname; --", :string, public?: true, default: "it's \"b\"\n; --"
                attribute :parent_id, :integer
            }
            relationships { belongs_to :parent, $name, define_attribute?: false }
            identities { identity :"by \"it\"", [:"it's \"a\"\nname; --"] });
        };
    }
    posts!(Here, "po\"sts\nDROP TABLE x; --", {});
    posts!(There, "po\"sts\nDROP TABLE x; --", { schema "ash_migrations %I's $ash$ \"x\"" });
    posts!(Elsewhere, "Po.sts", { schema "ash_migrations_fixed" });
    let schemas = [&*place.schema, "ash_migrations_fixed", "ash_migrations %I's $ash$ \"x\""];
    let option = |from: &str, to: &str| format!("{from}:{to}");
    let here = "po\"sts\nDROP TABLE x; --";
    let there = format!("{}.{here}", schemas[2]);
    let elsewhere = "ash_migrations_fixed.Po.sts";

    place.change_to(&[Here.into()]);
    ash::create_input(Here, map! {}, ()).unwrap();
    let mut catalogs = vec![place.catalog_of(&schemas)];
    let steps: [(Resource, String); 3] = [
        (There.into(), option(here, &there)),
        (Elsewhere.into(), option(&there, elsewhere)),
        (Here.into(), option(elsewhere, here)),
    ];
    for (resource, option) in steps {
        place.migrate(place.codegen().name("move").rename_table(option), &[resource]);
        catalogs.push(place.catalog_of(&schemas));
        // Nothing is lost, and the database still counts.
        assert_eq!(ash::count(resource, ()).unwrap(), catalogs.len() - 1);
        ash::create_input(
            resource,
            map! { "it's \"a\"\nname; --": format!("{}", catalogs.len()) },
            (),
        )
        .unwrap();
    }
    assert_same(&catalogs[0], &catalogs[3], "after going around");
    for before in catalogs.iter().rev().skip(1) {
        place.migrator().rollback(Rollback::Steps(1)).unwrap_or_else(|error| panic!("{error}"));
        assert_same(&place.catalog_of(&schemas), before, "after the way back");
    }
    assert_eq!(ash::count(Here, ()).unwrap(), 4);
    let files = std::fs::read_dir(place.directory.join("snapshots/mig_schemas")).unwrap();
    assert_eq!(files.count(), 1);
    client
        .batch_execute(
            "DROP SCHEMA \"ash_migrations %I's $ash$ \"\"x\"\"\"; DROP SCHEMA ash_migrations_fixed",
        )
        .unwrap();
}

#[test]
fn tables_that_belong_to_somebody_else_are_left_alone() {
    let Some(place) = Place::new("mig_left_out") else { return };
    table!(Author, mig_left_out, "authors", {}, { uuid_primary_key :id });
    table!(Foreign, mig_left_out, "authors", { migrate? false }, {
        uuid_primary_key :id
        attribute :added_by_others, :string
    });
    table!(Post, mig_left_out, "posts", {}, { uuid_primary_key :id }
        relationships { belongs_to :author, Foreign });
    place.change_to(&[Author.into()]);
    let changes = place.codegen().name("posts").generate(&[domain(&[Foreign.into(), Post.into()])]);
    let changes = changes.unwrap();
    assert_contains(&changes.notes().join("\n"), &["The table authors has `migrate? false` now"]);
    changes.write().unwrap();
    let up = changes.files().next().unwrap().1.to_owned();
    assert!(!up.contains("DROP TABLE") && !up.contains("added_by_others"), "{up}");
    assert_contains(&up, &["REFERENCES \"authors\" (\"id\");"]);
    assert!(!place.directory.join("snapshots/mig_left_out/authors.json").exists());
    place.migrator().run().unwrap();
    let again = place.codegen().generate(&[domain(&[Foreign.into(), Post.into()])]).unwrap();
    assert!(again.is_empty() && again.notes().is_empty());
}

#[test]
fn snapshots_are_easy_to_review() {
    let Some(place) = Place::new("mig_snapshots") else { return };
    table!(Author, mig_snapshots, "authors", { schema "crm"  migrate? false }, { uuid_primary_key :id });
    table!(Before, mig_snapshots, "posts", { references [author: [on_delete: :delete]] }, {
        uuid_primary_key :id
        attribute :title, :string, default: "x"
    }
    relationships { belongs_to :author, Author }
    identities { identity :title, [:title] { where expr(title != "") } });
    table!(After, mig_snapshots, "posts", { references [author: [on_delete: :delete]] }, {
        attribute :at, :utc_datetime
        attribute :title, :string, default: "x"
        uuid_primary_key :id
    }
    relationships { belongs_to :author, Author }
    identities { identity :title, [:title] { where expr(title != "") } });
    let read = || {
        let file = place.directory.join("snapshots/mig_snapshots/posts.json");
        std::fs::read_to_string(file).unwrap()
    };
    let write = |resource: Resource| {
        let domain = domain(&[Author.into(), resource]);
        place.codegen().name("x").generate(&[domain]).unwrap().write().unwrap();
    };
    write(Before.into());
    let before = read();
    assert_eq!(
        before,
        r#"{
  "format": 1,
  "schema": null,
  "table": "posts",
  "columns": [
    {
      "name": "id",
      "type": "uuid",
      "nullable": false,
      "default": "gen_random_uuid()",
      "generated": false
    },
    {
      "name": "title",
      "type": "text",
      "nullable": true,
      "default": "'x'::text",
      "generated": false
    },
    {
      "name": "author_id",
      "type": "uuid",
      "nullable": true,
      "default": null,
      "generated": false
    }
  ],
  "primary_key": {
    "name": "posts_pkey",
    "columns": [
      "id"
    ]
  },
  "identities": [
    {
      "index": "posts_title_index",
      "columns": [
        "title"
      ],
      "nils_distinct": true,
      "condition": "(\"title\" <> ''::text)"
    }
  ],
  "foreign_keys": [
    {
      "name": "posts_author_id_fkey",
      "column": "author_id",
      "references": {
        "schema": "crm",
        "table": "authors",
        "column": "id"
      },
      "on_delete": "CASCADE",
      "on_update": "NO ACTION"
    }
  ]
}
"#
    );
    // Only the new column is a difference, wherever it is defined.
    write(After.into());
    let after = read();
    let new: Vec<&str> =
        after.lines().skip_while(|line| !line.contains("\"at\"")).take(5).collect();
    assert_eq!(after.lines().count(), before.lines().count() + 7);
    assert_contains(&new.join("\n"), &["\"type\": \"timestamp(0)\""]);

    let file = place.directory.join("snapshots/mig_snapshots/posts.json");
    let fails = |text: &str, expected: &str| {
        std::fs::write(&file, text).unwrap();
        let error = place.codegen().name("x").generate(&[domain(&[Author.into(), After.into()])]);
        assert_contains(&error.unwrap_err().to_string(), &[expected, "posts.json"]);
    };
    fails(&after.replace("\"format\": 1", "\"format\": 2"), "it has the format 2");
    fails(&after.replace("\"nullable\"", "\"nulable\""), "nulable");
    fails(
        &after.replace("\"table\": \"posts\"", "\"table\": \"x\""),
        "does not belong to the table x",
    );
    fails("<<<<<<< HEAD", "can not be used");
}

#[test]
fn temporary_migrations_are_replaced() {
    let Some(place) = Place::new("mig_dev") else { return };
    table!(First, mig_dev, "posts", {}, { uuid_primary_key :id });
    table!(Second, mig_dev, "posts", {}, { uuid_primary_key :id  attribute :title, :string });
    table!(Third, mig_dev, "posts", {}, {
        uuid_primary_key :id
        attribute :title, :string
        attribute :body, :string
    });
    let files = || {
        let entries = std::fs::read_dir(place.directory.join("mig_dev")).unwrap();
        let mut names: Vec<String> =
            entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names.iter().map(|name| name.split_once('_').unwrap().1.to_owned()).collect::<Vec<_>>()
    };
    place.change_to(&[First.into()]);
    place.execute("INSERT INTO posts DEFAULT VALUES");
    let snapshots = place.snapshots();
    for (resource, columns) in [(Second.into(), 2), (Third.into(), 3), (Third.into(), 3)] {
        place.codegen().dev().generate(&[domain(&[resource])]).unwrap().write().unwrap();
        assert_eq!(files(), ["change.down.sql", "change.up.sql", "dev.down.sql", "dev.up.sql"]);
        place.migrator().run().unwrap();
        assert_eq!(
            place.catalog().iter().filter(|line| line.starts_with("column")).count(),
            columns
        );
    }
    assert_eq!(place.snapshots(), snapshots);
    let again = place.codegen().dev().generate(&[domain(&[Third.into()])]).unwrap();
    assert!(again.is_empty());
    let refused = place.migrator().production(true).run().unwrap_err().to_string();
    assert_contains(&refused, &["_dev is a temporary migration"]);

    // What `migrate` undoes on the database of a developer can be data that somebody needs.
    let changes = place.codegen().name("change").generate(&[domain(&[Third.into()])]).unwrap();
    changes.write().unwrap();
    place.execute("UPDATE posts SET title = 'kept'");
    let refused = place.migrator().production(true).run().unwrap_err().to_string();
    assert_contains(&refused, &["_dev has run on this database", "deletes what it has added"]);
    assert_eq!(place.texts("SELECT title FROM posts"), ["kept"]);

    place.migrator().run().unwrap();
    assert_eq!(files(), ["change.down.sql", "change.up.sql", "change.down.sql", "change.up.sql"]);
    assert_eq!(place.texts("SELECT count(*)::text FROM posts"), ["1"]);
    let versions = "SELECT name FROM ash_schema_migrations ORDER BY version";
    assert_eq!(place.texts(versions), ["change", "change"]);
    Postgres::drop_table(Third).unwrap();
}

#[test]
fn migrations_can_be_written_by_hand() {
    let Some(place) = Place::new("mig_hand") else { return };
    table!(Post, mig_hand, "posts", {}, { uuid_primary_key :id  attribute :rank, :integer, public?: true });
    let domain = [domain(&[Post.into()])];
    place.change_to(&[Post.into()]);
    let changes = place.codegen().name("AddCheck").generate_empty(&domain).unwrap();
    changes.write().unwrap();
    // It does nothing yet.
    assert_eq!(place.migrator().run().unwrap().len(), 1);
    place.migrator().rollback(Rollback::Steps(1)).unwrap();
    let files: Vec<&Path> = changes.files().map(|(path, _)| path).collect();
    assert!(files[0].to_str().unwrap().ends_with("_add_check.up.sql"), "{files:?}");
    std::fs::write(files[0], "ALTER TABLE posts ADD CONSTRAINT posts_rank_check CHECK (rank > 0)")
        .unwrap();
    std::fs::write(files[1], "ALTER TABLE posts DROP CONSTRAINT posts_rank_check").unwrap();
    place.migrator().run().unwrap();
    // The generator does not know it, and leaves it alone.
    assert!(place.codegen().generate(&domain).unwrap().is_empty());
    let error = ash::create_input(Post, map! { rank: 0 }, ()).unwrap_err().to_string();
    assert_contains(&error, &["rank: is invalid"]);

    assert!(place.codegen().generate_empty(&domain).is_err());
    assert!(place.codegen().name("dev").generate_empty(&domain).is_err());
    table!(Other, mig_hand_other, "others", {}, { uuid_primary_key :id });
    let several = [super::domain(&[Post.into(), Other.into()])];
    let error = place.codegen().name("x").generate_empty(&several).unwrap_err().to_string();
    assert_contains(&error, &["Choose one with the option `--repo`"]);
    let chosen = place.codegen().name("x").repo("mig_hand_other").generate_empty(&several).unwrap();
    assert!(
        chosen.files().all(|(path, _)| path.starts_with(place.directory.join("mig_hand_other")))
    );
}

#[test]
fn changes_are_written_to_the_directory_and_nowhere_else() {
    resource! {
        pub Post, domain: Shapes, data_layer: Postgres;
        postgres { table "../../../posts"  repo (Value::atom("../../mig_paths")) }
        attributes { uuid_primary_key :id }
        actions { defaults [:read] }
    }
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("migrations/mig_paths");
    _ = std::fs::remove_dir_all(&directory);
    let codegen = Codegen::new(&directory);
    let changes = codegen.clone().name("../../x/../y").generate(&[domain(&[Post.into()])]).unwrap();
    let files: Vec<PathBuf> = changes.files().map(|(path, _)| path.to_owned()).collect();
    assert_eq!(files.len(), 3);
    assert!(!directory.exists());
    changes.write().unwrap();
    let found = |directory: &Path| std::fs::read_dir(directory).unwrap().count();
    assert_eq!(found(&directory), 2);
    assert_eq!(found(&directory.join("%2e%2e%2f%2e%2e%2fmig_paths")), 2);
    assert!(
        directory
            .join("snapshots/%2e%2e%2f%2e%2e%2fmig_paths/%2e%2e%2f%2e%2e%2f%2e%2e%2fposts.json")
            .exists()
    );
    // Without a name, nothing is written either.
    _ = std::fs::remove_dir_all(&directory);
    let error = codegen.generate(&[domain(&[Post.into()])]).unwrap_err().to_string();
    assert_contains(&error, &["needs a name"]);
}

/// Tables and indexes of a schema share their names, also for the moment in between of two
/// statements.
#[test]
fn moved_tables_make_room_for_each_other() {
    let Some(place) = Place::new("mig_moved") else { return };
    support::client().batch_execute("DROP SCHEMA IF EXISTS ash_migrations_moved CASCADE").unwrap();
    macro_rules! named {
        ($name:ident, $table:literal, $field:ident, { $($schema:tt)* }) => {
            table!($name, mig_moved, $table, { $($schema)* }, { uuid_primary_key :id  attribute :$field, :string }
                identities { identity :name, [:$field] });
        };
    }
    named!(A, "a", one, {});
    named!(B, "b", two, {});
    named!(MovedA, "b", one, { schema "ash_migrations_moved" });
    named!(MovedB, "a", two, { schema "ash_migrations_moved" });
    // Would go through the name of one that stays.
    named!(Stays, "a", three, { schema "ash_migrations_moved" });
    named!(MovedC, "c", one, { schema "ash_migrations_moved" });
    let schemas = [&*place.schema, "ash_migrations_moved"];
    let named = || place.codegen().name("move");
    let around = |before: &[Resource], after: &[Resource], codegen: Codegen| {
        place.change_to(before);
        let first = place.catalog_of(&schemas);
        let [up, _] = place.migrate(codegen, after);
        assert!(!up.contains("DROP") && !up.contains("CREATE UNIQUE"), "{up}");
        let second = place.catalog_of(&schemas);
        place.migrator().rollback(Rollback::Steps(1)).unwrap_or_else(|error| panic!("{error}"));
        assert_same(&place.catalog_of(&schemas), &first, "after the way back");
        place.start_over();
        place.change_to(after);
        assert_same(&place.catalog_of(&schemas), &second, "compared with a new database");
        place.start_over();
    };
    let codegen =
        named().rename_table("a:ash_migrations_moved.b").rename_table("b:ash_migrations_moved.a");
    around(&[A.into(), B.into()], &[MovedA.into(), MovedB.into()], codegen);
    let codegen = named().rename_table("a:ash_migrations_moved.c");
    around(&[A.into(), Stays.into()], &[MovedC.into(), Stays.into()], codegen);
    support::client().batch_execute("DROP SCHEMA ash_migrations_moved").unwrap();
}
