//! Queries, loads, pages, aggregates and so on, on ETS and Mnesia.

pub mod codec;
pub mod run;

use ash::ResourceRef;
use ash::prelude::*;
use codec::items;
use serde_json::Value as Json;
use std::sync::OnceLock;

mod ets {
    use Ets as Layer;
    include!("resources.rs");
}
mod mnesia {
    use ash::data_layer::mnesia::Mnesia as Layer;
    include!("resources.rs");
}

/// A set of resources, which requests refer to by name.
#[derive(Clone, Copy)]
pub struct Layer(pub fn(&str) -> ResourceRef);
macro_rules! by_name {
    ($name:expr, $module:ident: $($resource:ident),*) => {
        match $name {
            $(stringify!($resource) => ResourceRef::of::<$module::$resource>(),)*
            name => panic!("unknown resource: {name}"),
        }
    };
}
impl Layer {
    const ETS: Layer = Layer(
        |name| by_name!(name, ets: Author, Post, Comment, Tag, PostTag, Follow, Item, Customer, Ticket, Doc, Sheet),
    );
    const MNESIA: Layer = Layer(
        |name| by_name!(name, mnesia: Author, Post, Comment, Tag, PostTag, Follow, Item, Customer, Ticket, Doc, Sheet),
    );
    pub fn reference(self, name: &str) -> ResourceRef {
        (self.0)(name)
    }
    pub fn resource(self, name: &str) -> Resource {
        self.reference(name).get()
    }
}

/// Stores the records that all requests read, once.
fn seed(seeds: &str) {
    static SEEDED: OnceLock<()> = OnceLock::new();
    SEEDED.get_or_init(|| {
        crate::configure();
        ash::data_layer::mnesia::Mnesia::start(Some(mnesia::Domain::domain()), &[]).unwrap();
        let seeds: Json = serde_json::from_str(seeds).unwrap();
        for group in items(&seeds) {
            for layer in [Layer::ETS, Layer::MNESIA] {
                let resource = layer.resource(codec::text(&group[0]));
                let opts = opts! { tenant: codec::decode(&group[1], layer) };
                for record in items(&group[2]) {
                    let Value::Map(input) = codec::decode(record, layer) else { unreachable!() };
                    ash::seed::seed(resource, (*input).clone(), opts.clone()).unwrap();
                }
            }
        }
    });
}

/// How a result differs from the one of the original.
fn difference(request: &Json, expected: &Json, actual: &Json) -> Option<String> {
    let mut sorted_by = vec![];
    fields_sorted_by(request, &mut sorted_by);
    let ordered = request["layer"] != "mnesia" && request["opts"]["lazy?"] != true;
    let raised = expected["raised"] == true;
    Comparison { sorted_by, ordered, raised }.compare(expected, actual, "")
}
/// The names of everything that some query in the request sorts by.
fn fields_sorted_by(json: &Json, names: &mut Vec<String>) {
    let is_sort = |json: &Json| {
        let sorts = ["sort", "sort_input", "distinct", "distinct_sort"];
        json.as_str().is_some_and(|text| sorts.contains(&text))
    };
    let mut add = |sort: &Json| {
        let sort = sort.to_string();
        let words = sort.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '.');
        names.extend(words.map(Into::into));
    };
    match json {
        Json::Array(items) => {
            if items.len() == 2 && is_sort(&items[0]) {
                add(&items[1]);
            }
            items.iter().for_each(|item| fields_sorted_by(item, names));
        }
        Json::Object(object) => {
            object.get("sort").into_iter().for_each(add);
            object.values().for_each(|item| fields_sorted_by(item, names));
        }
        _ => {}
    }
}
#[derive(Clone)]
struct Comparison {
    /// The original loads what it sorts by, and leaves it on the records whose order depended on
    /// it. Here it is on all of them or on none.
    sorted_by: Vec<String>,
    /// Mnesia has no order, and loading on related records that several records share mixes up theirs
    /// in the original.
    ordered: bool,
    /// Whether the original raised an error.
    raised: bool,
}
impl Comparison {
    fn without_raised(&self) -> Self {
        Comparison { raised: false, ..self.clone() }
    }
    fn compare(&self, expected: &Json, actual: &Json, path: &str) -> Option<String> {
        let differs = || Some(format!("{path}\n    original: {expected}\n    here:     {actual}"));
        match (expected, actual) {
            _ if crashed(expected) || is_known(expected) => None,
            // A result on one side and an error on the other
            (Json::Object(expected), Json::Object(actual))
                if expected.contains_key("error") != actual.contains_key("error") =>
            {
                differs()
            }
            // Raised errors do not know in which relationships they happened.
            (Json::Object(object), Json::Object(_))
                if path.ends_with("]") && object.contains_key("crumbs") && self.raised =>
            {
                let (mut expected, mut actual) = (expected.clone(), actual.clone());
                let length = items(&expected["path"]).len();
                let path_here = items(&actual["path"]);
                actual["path"] = path_here[path_here.len().saturating_sub(length)..].into();
                self.without_raised().compare(&expected.take(), &actual.take(), path)
            }
            (Json::Object(expected), Json::Object(actual)) => {
                let keys = expected.keys().chain(actual.keys());
                keys.into_iter().filter(|key| *key != "raised").find_map(|key| {
                    let path = format!("{path}.{key}");
                    match (expected.get(key), actual.get(key)) {
                        (Some(expected), Some(actual)) => self.compare(expected, actual, &path),
                        _ if path.ends_with(&format!(".f.{key}"))
                            && self.sorted_by.contains(key) =>
                        {
                            None
                        }
                        (expected, actual) => {
                            let show = |json: Option<&Json>| {
                                json.map_or("missing".to_owned(), Json::to_string)
                            };
                            let (expected, actual) = (show(expected), show(actual));
                            Some(format!(
                                "{path}\n    original: {expected}\n    here:     {actual}"
                            ))
                        }
                    }
                })
            }
            // Going from page to page ends where the original crashes.
            (Json::Array(left), Json::Array(right))
                if path == ".pages"
                    && left.last().is_some_and(|page| crashed(page) || is_known(page)) =>
            {
                let mut pairs = left.split_last()?.1.iter().zip(right).enumerate();
                pairs.find_map(|(i, (e, a))| self.compare(e, a, &format!("{path}[{i}]")))
            }
            (Json::Array(left), Json::Array(right)) if left.len() == right.len() => {
                let is_related =
                    path.contains(".f.") && left.iter().all(|item| item["f"].is_object());
                let (mut left, mut right) = (left.clone(), right.clone());
                if is_related && !self.ordered {
                    let key = |record: &Json| {
                        let fields = ["id", "post_id", "tag_id"].map(|name| &record["f"][name]);
                        format!("{fields:?}")
                    };
                    left.sort_by_cached_key(key);
                    right.sort_by_cached_key(key);
                }
                let mut pairs = left.iter().zip(&right).enumerate();
                pairs.find_map(|(i, (e, a))| self.compare(e, a, &format!("{path}[{i}]")))
            }
            _ if expected == actual => None,
            // The order of the keys of a map in a text is arbitrary.
            (Json::String(expected), Json::String(actual))
                if (expected.contains("%{") || expected.contains(" | "))
                    && words(expected) == words(actual) =>
            {
                None
            }
            _ => differs(),
        }
    }
}
/// Whether the original failed because of a mistake in its code, instead of telling about a mistake
/// in the request.
fn crashed(json: &Json) -> bool {
    let Some(error) = json.get("error") else { return false };
    let is_crash = |error: &Json| {
        error["kind"] == "Ash.Error.Unknown.UnknownError"
            && error["message"].as_str().is_some_and(|text| text.starts_with("** ("))
    };
    !error["exception"].is_null()
        || error["errors"].as_array().is_some_and(|e| e.iter().any(is_crash))
}
/// Results of the original that are different here on purpose, see `docs/porting.md`.
fn is_known(json: &Json) -> bool {
    // The last page of fewer records than fit on a page
    let message = json["error"]["errors"][0]["message"].as_str().unwrap_or_default();
    message.ends_with("is not a valid page option") && message.contains("offset: -")
}
fn words(text: &str) -> Vec<&str> {
    let mut words: Vec<_> = text.split([' ', ',', '{', '}']).collect();
    words.sort();
    words
}

/// Runs requests, and lists the ones whose result differs.
fn compare(seeds: &str, requests: &str, results: &str) -> (usize, Vec<String>) {
    seed(seeds);
    let cases: Vec<(&str, &str)> = requests.lines().zip(results.lines()).collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(6));
    let size = cases.len().div_ceil(threads).max(1);
    let differences = std::thread::scope(|scope| {
        let run = |(chunk, cases): (usize, &'_ [(&str, &str)])| {
            let mut differences = vec![];
            for (index, (request, expected)) in cases.iter().enumerate() {
                let request: Json = serde_json::from_str(request).unwrap();
                let expected: Json = serde_json::from_str(expected).unwrap();
                let actual = run::run(&request);
                if std::env::var("READING_PRINT").is_ok() {
                    println!("RESULT {} {actual}", chunk * size + index + 1);
                }
                if let Some(difference) = difference(&request, &expected, &actual) {
                    let line = chunk * size + index + 1;
                    differences.push(format!("{line}: {request}\n  at {difference}"));
                }
            }
            differences
        };
        let threads: Vec<_> =
            (cases.chunks(size).enumerate()).map(|chunk| scope.spawn(move || run(chunk))).collect();
        threads.into_iter().flat_map(|thread| thread.join().unwrap()).collect()
    });
    (cases.len(), differences)
}

#[test]
fn matches_the_original() {
    assert_same(include_str!("data/requests.jsonl"), include_str!("data/results.jsonl"));
}
#[test]
fn aggregates_match_the_original() {
    assert_same(
        include_str!("data/aggregates.jsonl"),
        include_str!("data/aggregate_results.jsonl"),
    );
}
/// Queries that ran and are read again, and records that are reloaded.
#[test]
fn reading_again_matches_the_original() {
    assert_same(include_str!("data/again.jsonl"), include_str!("data/again_results.jsonl"));
}
fn assert_same(requests: &str, results: &str) {
    let (count, differences) = compare(include_str!("data/seeds.json"), requests, results);
    assert!(
        differences.is_empty(),
        "{} of {count} differ:\n\n{}",
        differences.len(),
        differences.join("\n\n")
    );
}

/// Compares other requests than the ones in the repository. `READING` is a directory, and a list of
/// names of files in it: `READING=/tmp/x:1,2` compares `r1.jsonl` with `e1.jsonl` and so on. With
/// `DEFAULT_PAGES=1`, on both sides, pages are configured like they are by default.
#[test]
#[ignore = "needs files made by `tools/differential/reading`"]
fn compare_files() {
    let Ok(variable) = std::env::var("READING") else { return };
    let (directory, names) = variable.rsplit_once(':').unwrap();
    if std::env::var("DEFAULT_PAGES").is_ok() {
        crate::configure();
        ash::config::update(|config| {
            config.default_page_type = ash::page::PageType::Offset;
            config.show_keysets_for_all_actions = true;
        });
    }
    let read = |name: String| std::fs::read_to_string(format!("{directory}/{name}")).unwrap();
    let mut total = 0;
    for name in names.split(',') {
        let (count, differences) = compare(
            &read("seeds.json".into()),
            &read(format!("r{name}.jsonl")),
            &read(format!("e{name}.jsonl")),
        );
        println!("{name}: {} of {count} differ", differences.len());
        differences.iter().for_each(|difference| println!("{name}/{difference}\n"));
        total += differences.len();
    }
    assert_eq!(total, 0);
}
