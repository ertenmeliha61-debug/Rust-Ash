//! A data layer that stores nothing, for tests of definitions.

use ash::data_layer::{DataLayer, DlQuery, Feature};
use ash::{Atom, Domain, Resource};

/// Supports everything except for the features that `lacks` matches.
pub struct StubDataLayer {
    pub name: &'static str,
    pub lacks: fn(&Feature) -> bool,
}
impl DataLayer for StubDataLayer {
    fn name(&self) -> Atom {
        Atom::new(self.name)
    }
    fn can(&self, _resource: Resource, feature: Feature<'_>) -> bool {
        !(self.lacks)(&feature)
    }
    fn sections(&self) -> Vec<Atom> {
        vec![Atom::new("stub")]
    }
    fn resource_to_query(&self, _resource: Resource, _domain: Option<Domain>) -> DlQuery {
        DlQuery::new(())
    }
}

pub static CAPABLE: StubDataLayer = StubDataLayer { name: "Capable", lacks: |_| false };
pub static WITHOUT_TRANSACTIONS: StubDataLayer = StubDataLayer {
    name: "WithoutTransactions",
    lacks: |feature| matches!(feature, Feature::Transact),
};
