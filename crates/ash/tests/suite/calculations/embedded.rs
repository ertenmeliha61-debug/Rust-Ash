//! Calculations that return embedded values, and calculations of the members of unions.

use ash::CalculationContext;
use ash::prelude::*;

domain! {
    pub CalcEmbeddedDomain;
    resources { resource CalcContentAuthor }
}
resource! {
    pub CalcText, data_layer: :embedded;
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true, allow_nil?: false
        attribute :formatting, :atom {
            public? true
            constraints [one_of: [:plain, :markdown, :html]]
            default :plain
        }
        attribute :content_type, :string, public?: true, default: "text"
    }
    calculations { calculate :is_formatted, :boolean, expr(formatting != :plain), public?: true }
}
resource! {
    pub CalcProfile, data_layer: :embedded;
    attributes {
        uuid_primary_key :id { generated? false  public? true  writable? true }
        attribute :platform, :string, public?: true
    }
}
resource! {
    pub CalcContentAuthor, domain: CalcEmbeddedDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:create, :read] }
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :content, :union {
            public? true
            constraints [
                types: [
                    text: [type: CalcText, tag: :content_type, tag_value: "text"],
                    texts: [type: {:array, CalcText}],
                    grouped_texts: [type: {:array, {:array, CalcText}}],
                    note: [type: :string]
                ],
                storage: :type_and_value
            ]
        }
    }
    calculations { calculate :profiles, {:array, CalcProfile}, profiles, public?: true }
}
fn profiles(records: &[Record], _: &CalculationContext) -> Result<Vec<Value>> {
    let profile = |record: &Record| {
        let input = map! { id: record["id"].clone(), platform: "Some platform" };
        Ok(list![ash::create_input(CalcProfile::resource(), input, ())?])
    };
    records.iter().map(profile).collect()
}

/// The content of an author, after loading something on it.
fn content(content: impl Into<Value>, member: &str, load: &str) -> Value {
    let input = map! { content: content.into() };
    let author = ash::create_input(CalcContentAuthor::resource(), input, ()).unwrap();
    let load = LoadStatement::from([(member, [load])]);
    ash::load(author, ("content", load), ()).unwrap().value("content")
}
fn text(text: &str) -> Map {
    map! { text: text, content_type: "text" }
}

#[test]
fn embedded_values_can_be_returned() {
    let author = ash::create_input(CalcContentAuthor::resource(), map! {}, ()).unwrap();
    let author = ash::load(author, "profiles", ()).unwrap();
    let profiles = author.related_list("profiles");
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0]["platform"], "Some platform".into());
    assert_eq!(profiles[0]["id"], author["id"]);
}

#[test]
fn members_of_unions_are_loaded_on() {
    let note = content("Just a note", "text", "is_formatted");
    assert_eq!(note, Value::union("note", "Just a note"));
    let loaded = content(text("Text content"), "text", "is_formatted").field("value");
    assert_eq!(loaded.field("text"), "Text content".into());
    assert_eq!(loaded.field("is_formatted"), false.into());
}

#[test]
fn lists_in_unions_are_loaded_on() {
    let is_formatted = |value: &Value| (value.field("text"), value.field("is_formatted"));
    let expected = |text: &str| (Value::from(text), Value::from(false));
    let texts = Value::union("texts", list![text("first"), text("second")]);
    let loaded = content(texts, "texts", "is_formatted").field("value");
    let loaded: Vec<_> = loaded.as_list().unwrap().iter().map(is_formatted).collect();
    assert_eq!(loaded, [expected("first"), expected("second")]);

    let groups = list![list![text("a"), text("b")], list![text("c")]];
    let groups = Value::union("grouped_texts", groups);
    let loaded = content(groups, "grouped_texts", "is_formatted").field("value");
    let group =
        |group: &Value| -> Vec<_> { group.as_list().unwrap().iter().map(is_formatted).collect() };
    let loaded: Vec<_> = loaded.as_list().unwrap().iter().map(group).collect();
    assert_eq!(loaded, [vec![expected("a"), expected("b")], vec![expected("c")]]);
}
