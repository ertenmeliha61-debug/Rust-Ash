//! Conversion of tenants (`Ash.ToTenant`).

use crate::{Resource, Value};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

type Converter = Arc<dyn Fn(&crate::Record, Resource) -> Value + Send + Sync>;
static CONVERTERS: LazyLock<RwLock<HashMap<crate::Atom, Converter>>> =
    LazyLock::new(Default::default);

/// Defines how a record of `tenant_resource` is used as a tenant.
pub fn register_converter(
    tenant_resource: Resource,
    convert: impl Fn(&crate::Record, Resource) -> Value + Send + Sync + 'static,
) {
    CONVERTERS.write().insert(tenant_resource.name(), Arc::new(convert));
}
/// The value the data layer sees for a tenant. Records use the converter of their resource;
/// everything else is used as it is.
pub fn to_tenant(tenant: &Value, resource: Resource) -> Value {
    match tenant {
        Value::Record(record) => match CONVERTERS.read().get(&record.resource.name()).cloned() {
            Some(convert) => convert(record, resource),
            None => tenant.clone(),
        },
        other => other.clone(),
    }
}
