//! Generators of test data (`Ash.Generator`).
//!
//! A [`Gen`] produces random values. Combine them with the constructors and methods of [`Gen`],
//! get one for the input of an action or the attributes of a resource with
//! [`changeset_generator`] and [`seed_generator`], and create records with [`generate`] and
//! [`generate_many`].
//!
//! ```
//! use ash::generator::{Gen, GeneratorOpts, changeset_generator, generate, sequence};
//! use ash::prelude::*;
//! # resource! {
//! #     pub User, domain: Accounts, data_layer: Ets;
//! #     attributes {
//! #         uuid_primary_key :id
//! #         attribute :name, :string, public?: true
//! #         attribute :age, :integer, public?: true
//! #     }
//! #     actions { create :register { accept :* } }
//! # }
//! # domain! { pub Accounts; resources { resource User } }
//!
//! fn user() -> Gen<Changeset> {
//!     changeset_generator(
//!         User,
//!         "register",
//!         GeneratorOpts::new().defaults(map! {
//!             name: sequence("user_name", |i| format!("User {i}")),
//!             age: Gen::integer(18..=99),
//!         }),
//!     )
//! }
//!
//! # fn main() -> ash::Result<()> {
//! let user = generate(user())?;
//! assert_eq!(user["name"], "User 0".into());
//! # Ok(())
//! # }
//! ```

mod api;
mod combinators;
mod sequence;

pub use api::*;
pub use combinators::StringKind;
pub use sequence::*;

use crate::Value;
use rand::SeedableRng;
use rand::rngs::StdRng;
use std::sync::Arc;

/// Generates random values.
pub struct Gen<T = Value>(pub Arc<dyn Fn(&mut StdRng) -> T + Send + Sync>);
impl<T> Clone for Gen<T> {
    fn clone(&self) -> Self {
        Gen(self.0.clone())
    }
}
impl<T> std::fmt::Debug for Gen<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("#Gen<>")
    }
}
impl<T: 'static> Gen<T> {
    pub fn new(f: impl Fn(&mut StdRng) -> T + Send + Sync + 'static) -> Self {
        Gen(Arc::new(f))
    }
    pub fn generate(&self, rng: &mut StdRng) -> T {
        (self.0)(rng)
    }
    /// Generates one value with a randomly seeded generator.
    pub fn sample(&self) -> T {
        self.generate(&mut StdRng::from_os_rng())
    }
    pub fn sample_many(&self, count: usize) -> Vec<T> {
        let mut rng = StdRng::from_os_rng();
        (0..count).map(|_| self.generate(&mut rng)).collect()
    }
    /// The same values on every run, for reproducible tests.
    pub fn sample_seeded(&self, seed: u64, count: usize) -> Vec<T> {
        let mut rng = StdRng::seed_from_u64(seed);
        (0..count).map(|_| self.generate(&mut rng)).collect()
    }
}
/// Lets generators be used as values in the maps given to [`GeneratorOpts`] and friends.
impl From<Gen> for Value {
    fn from(value: Gen) -> Self {
        Value::opaque(value)
    }
}
impl From<&Gen> for Value {
    fn from(value: &Gen) -> Self {
        Value::opaque(value.clone())
    }
}
/// A generator inside of a value generates; everything else is a constant.
impl From<Value> for Gen {
    fn from(value: Value) -> Self {
        match &value {
            Value::Opaque(opaque) => match opaque.downcast_ref::<Gen>() {
                Some(generator) => generator.clone(),
                None => Gen::constant(value),
            },
            _ => Gen::constant(value),
        }
    }
}
