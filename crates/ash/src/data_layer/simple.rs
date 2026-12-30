//! The data layer of resources without storage (`Ash.DataLayer.Simple`): reads run over data that
//! was given with [`set_data`], and writes only return the resulting record.

use super::memory::{Reader, put_bulk_metadata};
use super::*;
use crate::error::ErrorKind;
use crate::sort::runtime::runtime_sort;

/// The default data layer.
pub struct Simple;

/// Sets the records that a query for a resource without a data layer runs over. Usually called by a
/// `before_action` hook of a preparation.
pub fn set_data(query: impl Into<Query>, data: Vec<Record>) -> Query {
    let query = query.into();
    let mut by_resource = Map::new();
    by_resource.insert(query.resource, Value::list(data));
    query.set_context(Map::new().with("data_layer", Map::new().with("data", by_resource)))
}

#[derive(Clone)]
struct SimpleQuery {
    resource: Resource,
    domain: Option<Domain>,
    data: Option<Vec<Record>>,
    filter: Option<Filter>,
    sort: Sort,
    limit: Option<usize>,
    offset: usize,
    tenant: Option<Value>,
    context: Map,
}
impl SimpleQuery {
    fn run(self) -> Result<Vec<Record>, AshError> {
        let Some(data) = self.data else {
            return Err(AshError::new(ErrorKind::NoDataProvided).message(format!(
                "No data provided to resource {}. Perhaps you are missing a call to \
                 `ash::data_layer::simple::set_data`?.\n\n\
                 Another common cause of this is failing to add a data layer for a resource. You \
                 can add a data layer like so:\n\n\
                 `resource! {{ pub {}, data_layer: Ets; .. }}`\n",
                self.resource.name(),
                self.resource.name().rsplit([':', '.']).next().unwrap_or_default(),
            )));
        };
        let context = Reader::from_context(self.domain, &self.context);
        let reader = Reader { tenant: self.tenant, ..context };
        let mut records = reader.filter(data, self.filter.as_ref())?;
        records = runtime_sort(records, &self.sort, &reader.eval_opts(self.resource))?;
        Ok(records.into_iter().skip(self.offset).take(self.limit.unwrap_or(usize::MAX)).collect())
    }
}
fn change(query: DlQuery, f: impl FnOnce(&mut SimpleQuery)) -> DlResult<DlQuery> {
    let mut query: SimpleQuery = query.take();
    f(&mut query);
    Ok(DlQuery::new(query))
}

impl DataLayer for Simple {
    fn name(&self) -> Atom {
        Atom::new("Ash.DataLayer.Simple")
    }
    fn can(&self, _: Resource, feature: Feature<'_>) -> bool {
        matches!(
            feature,
            Feature::Create
                | Feature::BulkCreate
                | Feature::Update
                | Feature::Destroy
                | Feature::Sort
                | Feature::SortType(_)
                | Feature::Limit
                | Feature::Offset
                | Feature::Filter
                | Feature::FilterOperator(_)
                | Feature::FilterFunction(_)
                | Feature::BooleanFilter
                | Feature::NestedExpressions
                | Feature::CompositePrimaryKey
                | Feature::Multitenancy
        )
    }
    fn resource_to_query(&self, resource: Resource, domain: Option<Domain>) -> DlQuery {
        DlQuery::new(SimpleQuery {
            resource,
            domain,
            data: None,
            filter: None,
            sort: vec![],
            limit: None,
            offset: 0,
            tenant: None,
            context: Map::new(),
        })
    }
    fn filter(&self, query: DlQuery, filter: &Filter, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.filter = Some(filter.clone()))
    }
    fn sort(&self, query: DlQuery, sort: &Sort, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.sort = sort.clone())
    }
    fn limit(&self, query: DlQuery, limit: usize, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.limit = Some(limit))
    }
    fn offset(&self, query: DlQuery, offset: usize, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.offset = offset)
    }
    fn set_tenant(&self, _: Resource, query: DlQuery, tenant: &Value) -> DlResult<DlQuery> {
        change(query, |query| query.tenant = tenant.clone().into_option())
    }
    fn set_context(&self, _: Resource, query: DlQuery, context: &Map) -> DlResult<DlQuery> {
        change(query, |query| {
            let data = context
                .get_atom("data_layer")
                .and_then(|data_layer| data_layer.get_field("data"))
                .and_then(|data| data.as_map()?.get(&Value::Resource(query.resource)));
            if let Some(data) = data {
                let records = data.clone().wrap_list().into_iter();
                query.data = Some(records.filter_map(Value::into_record).collect());
                query.context = context.clone();
            }
        })
    }
    fn run_query(&self, query: DlQuery, _: Resource) -> DlResult<Vec<Record>> {
        Ok(query.take::<SimpleQuery>().run()?)
    }

    fn create(&self, _: Resource, changeset: &Changeset) -> DlResult<Record> {
        Ok(changeset.apply_attributes()?)
    }
    fn bulk_create(
        &self,
        _: Resource,
        changesets: Vec<Changeset>,
        options: &BulkCreateOptions,
    ) -> DlResult<BulkWrite> {
        if !options.return_records {
            return Ok(BulkWrite::default());
        }
        let create = |changeset: &Changeset| {
            let mut record = changeset.apply_attributes()?;
            put_bulk_metadata(&mut record, changeset);
            Ok(record)
        };
        let records = changesets.iter().map(create).collect::<Result<_, AshError>>()?;
        Ok(BulkWrite { records: Some(records), failed: vec![] })
    }
    fn update(&self, _: Resource, changeset: &Changeset) -> DlResult<Record> {
        Ok(changeset.apply_attributes()?)
    }
    fn destroy(&self, _: Resource, _: &Changeset) -> DlResult<()> {
        Ok(())
    }
}
