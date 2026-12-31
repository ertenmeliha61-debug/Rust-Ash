//! What a cache for reads needs from Ash: a place in front of the data layer, and to hear of all writes.
//!
//! An extension gives its [`ReadCache`] with
//! [`Extension::read_cache`](crate::resource::Extension::read_cache). The crate `ash-cache` has one.

use super::DlResult;
use crate::query::QueryCalculation;
use crate::{Atom, Expr, Query, Record, Resource, process};
use parking_lot::{Mutex, RwLock};
use std::sync::Arc;

/// A read as the data layer gets it. The policies are part of the filter, and the templates in it are filled in.
#[derive(Clone, Copy)]
pub struct FinalRead<'a> {
    pub query: &'a Query,
    /// What the data layer calculates. The query does not have them any more.
    pub calculations: &'a [(QueryCalculation, Expr)],
}

/// Keeps the results of reads.
pub trait ReadCache: Send + Sync + 'static {
    /// Tells it from others, for example `MyApp.Cache`.
    fn name(&self) -> Atom;
    /// Returns what was kept, or the result of `run`, which asks the data layer.
    ///
    /// This is not called for manual actions, for relationships that are loaded with a lateral join, and for
    /// reads whose result is known already. The after action hooks and the checks of authorizers that look at
    /// the records run later, on whatever is returned.
    fn read(
        &self,
        read: FinalRead<'_>,
        run: Box<dyn FnOnce() -> DlResult<Vec<Record>> + '_>,
    ) -> DlResult<Vec<Record>>;
    /// Records of the resource may have been written, and everybody can see it now. Also called when a write
    /// has failed without a transaction, since a part of it may have happened.
    fn written(&self, resource: Resource);
}

/// The cache of a resource.
pub fn of(resource: Resource) -> Option<&'static dyn ReadCache> {
    resource.def().dsl.extensions.iter().find_map(|extension| extension.read_cache())
}

static LISTENERS: RwLock<Vec<&'static dyn ReadCache>> = RwLock::new(vec![]);

/// Tells a cache about the writes of all resources in this process, and not only of those that use it.
pub fn listen(cache: &'static dyn ReadCache) {
    let mut listeners = LISTENERS.write();
    if !listeners.iter().any(|other| other.name() == cache.name()) {
        listeners.push(cache);
    }
}
fn tell(resource: Resource) {
    let own = of(resource);
    own.into_iter().for_each(|cache| cache.written(resource));
    let listeners = LISTENERS.read().clone();
    let others =
        listeners.into_iter().filter(|cache| own.is_none_or(|own| own.name() != cache.name()));
    others.for_each(|cache| cache.written(resource));
}

const OPEN: &str = "ash.written";
/// The open transactions, the innermost last.
type Transactions = Vec<Arc<Transaction>>;
struct Transaction {
    resource: Resource,
    written: Mutex<Vec<Resource>>,
}
impl Transaction {
    fn includes(&self, resource: Resource) -> bool {
        let data_layer = resource.data_layer();
        self.resource.data_layer().name() == data_layer.name()
            && data_layer.share_transactions(resource, self.resource)
    }
}

/// Notes a write, and tells the caches when its transaction is committed. Nobody else can see it before. Ash does this
/// itself for everything that a data layer writes for it. Call it for writes that go around it, such as SQL.
pub fn wrote(resource: Resource) {
    let open = process::handle::<Transactions>(OPEN);
    let transaction = open.iter().flat_map(|open| open.iter().rev());
    match transaction.into_iter().find(|transaction| transaction.includes(resource)) {
        Some(transaction) => {
            let mut written = transaction.written.lock();
            if !written.contains(&resource) {
                written.push(resource);
            }
        }
        None => tell(resource),
    }
}

/// Collects what is written in a new transaction.
pub(super) struct Writes {
    transaction: Arc<Transaction>,
    before: Option<Arc<Transactions>>,
}
impl Writes {
    pub fn collect(resource: Resource) -> Self {
        let transaction = Arc::new(Transaction { resource, written: Mutex::default() });
        let before = process::handle::<Transactions>(OPEN);
        let mut open = before.as_deref().cloned().unwrap_or_default();
        open.push(transaction.clone());
        process::put_handle(OPEN, Arc::new(open));
        Writes { transaction, before }
    }
    pub fn committed(self) {
        let written = std::mem::take(&mut *self.transaction.written.lock());
        drop(self);
        written.into_iter().for_each(tell);
    }
}
impl Drop for Writes {
    fn drop(&mut self) {
        match self.before.take() {
            Some(before) => process::put_handle(OPEN, before),
            None => process::delete_handle(OPEN),
        }
    }
}
