use crate::page::Page;
use crate::{Atom, Map, Resource, Value};
use indexmap::IndexMap;

/// Where a record comes from (Ecto's `__meta__.state`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RecordState {
    /// Not persisted yet.
    #[default]
    Built,
    Loaded,
    Deleted,
}

/// An instance of a resource, as returned by actions.
///
/// ```
/// use ash::prelude::*;
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes {
/// #         uuid_primary_key :id
/// #         attribute :title, :string, public?: true, allow_nil?: false
/// #         attribute :score, :integer, public?: true, default: 0
/// #     }
/// #     relationships { has_many :comments, Comment, public?: true }
/// #     actions {
/// #         defaults [:read, :destroy, create: :*, update: :*]
/// #         read :search {
/// #             argument :text, :string
/// #             filter expr(contains(title, ^arg(:text)))
/// #         }
/// #         action :publish_all, :integer {
/// #             argument :limit, :integer, constraints: [min: 1]
/// #             run |input, _| Ok(input.get_argument("limit"))
/// #         }
/// #     }
/// # }
/// # resource! {
/// #     pub Comment, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :body, :string, public?: true }
/// #     relationships { belongs_to :post, Post, public?: true }
/// #     actions { defaults [:read, create: :*] }
/// # }
/// # domain! { pub Blog; resources { resource Post  resource Comment } }
///
/// # fn main() -> ash::Result<()> {
/// let post = ash::create_input(Post, map! { title: "Hello" }, ())?;
/// assert_eq!(post["title"], "Hello".into());
/// let title: String = post.get_as("title")?;
/// assert_eq!(title, "Hello");
///
/// // Relationships, calculations and aggregates have to be loaded.
/// assert!(post["comments"].is_not_loaded());
/// let post = ash::load(post, "comments", ())?;
/// assert!(post.related_list("comments").is_empty());
/// # Ok(())
/// # }
/// ```
/// `fields` holds every field of the resource: attributes, relationships, and the calculations and
/// aggregates that define a field. Fields that were not requested hold [`Value::NotLoaded`].
/// Results of anonymous calculations and aggregates, and of ones with `field? false`, are kept in
/// `calculations` and `aggregates`.
#[derive(Clone)]
pub struct Record {
    pub resource: Resource,
    pub fields: IndexMap<Atom, Value>,
    pub calculations: Map,
    pub aggregates: Map,
    /// Arbitrary metadata (`__metadata__`): selected fields, keysets, lateral join sources, action
    /// metadata, `tenant`, and so on.
    pub metadata: Map,
    pub state: RecordState,
}

impl Record {
    /// A new, unpersisted record with every field at its struct default: `nil` for attributes, and
    /// not loaded for relationships, calculations and aggregates.
    pub fn new(resource: impl Into<Resource>) -> Self {
        let resource = resource.into();
        Record {
            resource,
            fields: resource.default_fields().clone(),
            calculations: Map::new(),
            aggregates: Map::new(),
            metadata: Map::new(),
            state: RecordState::Built,
        }
    }
    /// Builds a record and sets fields without any casting or validation (`struct/2`).
    pub fn build(resource: impl Into<Resource>, fields: impl Into<Map>) -> Self {
        let mut record = Record::new(resource);
        for (key, value) in fields.into() {
            if let Some(name) = key.as_text().and_then(Atom::existing)
                && record.fields.contains_key(&name)
            {
                record.fields.insert(name, value);
            }
        }
        record
    }
    /// The value of a field, or `None` when the resource has no such field.
    pub fn get(&self, field: impl Into<Atom>) -> Option<&Value> {
        self.fields.get(&field.into())
    }
    /// The value of a field, with unknown fields as `nil` (`Map.get/2`).
    pub fn value(&self, field: impl Into<Atom>) -> Value {
        self.get(field).cloned().unwrap_or(Value::Nil)
    }
    pub fn put(&mut self, field: impl Into<Atom>, value: impl Into<Value>) -> &mut Self {
        self.fields.insert(field.into(), value.into());
        self
    }
    /// Builder style [`Record::put`].
    pub fn with(mut self, field: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.put(field, value);
        self
    }
    /// A field converted to a Rust type.
    pub fn get_as<T: crate::FromValue>(&self, field: impl Into<Atom>) -> crate::Result<T> {
        T::from_value(self.value(field))
    }
    pub fn get_metadata(&self, key: impl Into<Atom>) -> Option<&Value> {
        self.metadata.get_atom(key)
    }
    pub fn put_metadata(&mut self, key: impl Into<Atom>, value: impl Into<Value>) -> &mut Self {
        self.metadata.put(key, value);
        self
    }
    /// The values of the primary key fields, as a map.
    pub fn primary_key(&self) -> Map {
        self.resource.primary_key().iter().map(|k| (Value::Atom(*k), self.value(*k))).collect()
    }
    /// The related record of a loaded to-one relationship.
    pub fn related(&self, relationship: impl Into<Atom>) -> Option<&Record> {
        self.get(relationship).and_then(Value::as_record)
    }
    /// The related records of a loaded to-many relationship, or the calculated list of records. When
    /// the relationship was loaded with a page, the records of the page.
    pub fn related_list(&self, relationship: impl Into<Atom>) -> Vec<Record> {
        match self.get(relationship) {
            Some(Value::List(l)) => l.iter().filter_map(|v| v.as_record().cloned()).collect(),
            Some(Value::Record(r)) => vec![(**r).clone()],
            Some(value) => value.as_page().map(|page| page.results.clone()).unwrap_or_default(),
            None => vec![],
        }
    }
    /// The page of related records of a relationship that was loaded with one, for
    /// [`page`](crate::page()).
    pub fn related_page(&self, relationship: impl Into<Atom>) -> Option<&Page> {
        self.get(relationship).and_then(Value::as_page)
    }
}

/// `record["field"]`. Panics when the resource has no such field.
impl std::ops::Index<&str> for Record {
    type Output = Value;
    fn index(&self, field: &str) -> &Value {
        self.get(field).unwrap_or_else(|| panic!("{:?} has no field `{field}`", self.resource))
    }
}
