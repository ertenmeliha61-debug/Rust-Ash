//! What `docs/data.md` promises about the search.

use ash::describe::FeatureKind;
use ash::prelude::*;
use ash::resource::Extension;
use ash_data::search::{matching, search_by};
use ash_data::{Archive, Search};

const DISHES: [(&str, &str); 7] = [
    ("Kimchi stew", "Hot, with tofu"),
    ("Tofu stew", "Mild. Goes well with kimchi"),
    ("김치찌개", "두부가 들어간 매운 찌개"),
    ("牛肉麵", "台灣的牛肉湯麵"),
    ("ラーメン", "味噌 or 醤油"),
    ("50%_off \"menu\"", "C:\\sale"),
    ("Milkshake", ""),
];
/// What both data layers find, by the start of the name.
const FOUND: [(&str, &[&str]); 11] = [
    ("KIMCHI", &["Kimchi", "Tofu"]),
    ("tofu stew", &["Tofu", "Kimchi"]),
    ("찌개 두부", &["김치"]),
    ("牛肉", &["牛肉"]),
    ("メン", &["ラー"]),
    ("milkshake or sale", &[]),
    ("kimchi -tofu", &["Tofu", "Kimchi"]),
    ("%", &["50%"]),
    ("\"menu", &["50%"]),
    ("\\", &["50%"]),
    ("' OR 1=1", &[]),
];
fn check(resource: Resource, skip: &[&str]) {
    for (name, description) in DISHES {
        let input = map! { name: name, description: description };
        ash::create_input(resource, input, ()).unwrap();
    }
    let find = |text: &str| -> Vec<String> {
        let query = Query::new(resource).for_read("search_text", map! { query: text }, ());
        let found = ash::read(query, ()).unwrap();
        found.into_iter().map(|record| record["name"].to_string()).collect()
    };
    for (text, expected) in FOUND.iter().filter(|(text, _)| !skip.contains(text)) {
        let found = find(text);
        let fits = found.len() == expected.len()
            && expected.iter().all(|start| found.iter().any(|name| name.starts_with(start)));
        assert!(fits, "{text}: {found:?}");
    }
    assert!(find("kimchi")[0].starts_with("Kimchi"));
    assert_eq!(find(" ").len(), DISHES.len());
}

resource! {
    pub Dish, domain: Menu, data_layer: Ets, extensions: [Archive, Search];

    search { fields [:name, :description] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, labels: [ko: "이름", en: "Name"]
        attribute :description, :string, public?: true, constraints: [allow_empty?: true]
        attribute :price, :integer, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*]
        read :cheap {
            argument :text, :string
            prepare search_by(:text)
            filter expr(price < 10)
        }
    }
}
domain! { pub Menu; resources { resource Dish } }

#[test]
fn all_words_are_found() {
    Menu::domain().verify().unwrap();
    // PostgreSQL knows no punctuation in front of a word.
    check(Dish::resource(), &["kimchi -tofu"]);

    // What is in the archive is not found, whatever the order of the extensions.
    let milk = ash::read(matching(Query::new(Dish), "milk"), ()).unwrap().into_records().remove(0);
    ash::destroy(&milk, ()).unwrap();
    let search = Query::new(Dish).for_read("search_text", map! { query: "milk" }, ());
    assert_eq!(ash::read(search, ()).unwrap().len(), 0);

    let dish = Dish::resource();
    for action in ["search_text", "cheap"] {
        let features = Search.describe_action(dish, dish.action(action).unwrap()).features;
        assert_eq!(features[0].kind, FeatureKind::Search);
        assert_eq!(features[0].title.text("en"), "Searches Name and description");
    }
}

#[cfg(feature = "postgres")]
mod database {
    use super::*;
    use ash_data::search::index_sql;
    use ash_postgres::{CreateTable, Postgres, Repo};
    use std::thread;
    use std::time::{Duration, Instant};

    resource! {
        pub Meal, domain: Kitchen, data_layer: Postgres, extensions: [Search];
        postgres { table "data_test_meals" }
        search { fields [:name, :description]  languages [:simple, :english] }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :description, :string, public?: true
        }
        actions { defaults [:read, create: :*] }
    }
    domain! { pub Kitchen; resources { resource Meal } }

    #[test]
    fn postgres_finds_the_same() {
        let Ok(url) = std::env::var("ASH_POSTGRES_URL") else {
            return eprintln!("skipped, because ASH_POSTGRES_URL is not set");
        };
        // A small table is read as a whole, unless PostgreSQL is told not to.
        let hint = if url.contains('?') { '&' } else { '?' };
        let options = "options=-c%20enable_seqscan%3Doff";
        Repo::connect(&format!("{url}{hint}{options}")).unwrap().start();
        Postgres::drop_table(Meal).unwrap();
        CreateTable::new(Meal).run().unwrap();
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        client.batch_execute(&index_sql(Meal).unwrap()).unwrap();
        check(Meal::resource(), &[]);
        // `:english` knows the plural.
        let stews = ash::read(matching(Query::new(Meal), "stews"), ()).unwrap();
        assert_eq!(stews.len(), 2);

        // The indexes fit to the queries. PostgreSQL counts that ten seconds later, unless it is asked to do it now.
        let flush = expr!(fragment("pg_stat_force_next_flush()::text IS NOT NULL"));
        ash::read(Query::new(Meal).filter(flush), ()).unwrap();
        let used = "SELECT count(*) FROM pg_stat_user_indexes
            WHERE relname = 'data_test_meals' AND indexrelname LIKE '%search%' AND idx_scan > 0";
        let start = Instant::now();
        while client.query_one(used, &[]).unwrap().get::<_, i64>(0) < 3 {
            assert!(start.elapsed() < Duration::from_secs(20), "an index is not used");
            thread::sleep(Duration::from_millis(100));
        }
    }
}
