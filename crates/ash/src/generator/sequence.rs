//! Generators with state: sequences, and values that are only generated once.

use super::Gen;
use crate::Value;
use parking_lot::Mutex;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// The state of a sequence. Clones share the state, also between threads.
#[derive(Clone, Default, Debug)]
pub struct Sequence(Arc<Mutex<Option<Value>>>);
/// The state of a value that is generated once. Clones share the state, also between threads.
#[derive(Clone, Default, Debug)]
pub struct Once(Arc<Mutex<Option<Value>>>);

thread_local! {
    static SEQUENCES: RefCell<HashMap<Value, Sequence>> = RefCell::default();
    static ONCE: RefCell<HashMap<Value, Once>> = RefCell::default();
}

impl Sequence {
    /// Advances the state with `sequencer`, which is given the previous state, and returns it.
    pub fn next(&self, sequencer: impl FnOnce(Option<&Value>) -> Value) -> Value {
        let mut state = self.0.lock();
        let next = sequencer(state.as_ref());
        *state = Some(next.clone());
        next
    }
}
impl Once {
    pub fn get(&self, f: impl FnOnce() -> Value) -> Value {
        self.0.lock().get_or_insert_with(f).clone()
    }
}
fn increment(state: Option<&Value>) -> Value {
    Value::from(state.and_then(Value::as_int).unwrap_or(-1) + 1)
}

/// The state of a named sequence, which is created when necessary. Names belong to a thread, so
/// that tests do not influence each other. Use [`sequence_of`] with the result to continue a
/// sequence in another thread.
pub fn initialize_sequence(identifier: impl Into<Value>) -> Sequence {
    SEQUENCES.with_borrow_mut(|all| all.entry(identifier.into()).or_default().clone())
}
/// Forgets a sequence, so that it starts from the beginning.
pub fn stop_sequence(identifier: impl Into<Value>) {
    SEQUENCES.with_borrow_mut(|all| all.remove(&identifier.into()));
}
/// Generates a value from a number that starts at 0 and grows with every generated value.
///
/// ```
/// use ash::generator::{Gen, sequence};
/// use ash::prelude::*;
///
/// let users = Gen::fixed_map(map! { email: sequence("email", |i| format!("user{i}@example.com")) });
/// assert_eq!(users.sample().field("email"), "user0@example.com".into());
/// assert_eq!(users.sample().field("email"), "user1@example.com".into());
/// ```
pub fn sequence<V: Into<Value>>(
    identifier: impl Into<Value>,
    generator: impl Fn(i128) -> V + Send + Sync + 'static,
) -> Gen {
    let numbers = move |state: Value| generator(state.as_int().unwrap_or_default());
    sequence_of(initialize_sequence(identifier), numbers, increment)
}
/// [`sequence`] with a function that computes the next state from the previous one.
pub fn sequence_with<V: Into<Value>>(
    identifier: impl Into<Value>,
    generator: impl Fn(Value) -> V + Send + Sync + 'static,
    sequencer: impl Fn(Option<&Value>) -> Value + Send + Sync + 'static,
) -> Gen {
    sequence_of(initialize_sequence(identifier), generator, sequencer)
}
/// [`sequence_with`] for a state created with [`initialize_sequence`].
pub fn sequence_of<V: Into<Value>>(
    sequence: Sequence,
    generator: impl Fn(Value) -> V + Send + Sync + 'static,
    sequencer: impl Fn(Option<&Value>) -> Value + Send + Sync + 'static,
) -> Gen {
    Gen::repeatedly(move || generator(sequence.next(&sequencer)).into())
}
/// The next value of a sequence, without a generator.
pub fn next_in_sequence<V: Into<Value>>(
    identifier: impl Into<Value>,
    f: impl FnOnce(i128) -> V,
) -> Value {
    f(initialize_sequence(identifier).next(increment).as_int().unwrap_or_default()).into()
}

/// The state of a named value that is only generated once. Works like [`initialize_sequence`].
pub fn initialize_once(identifier: impl Into<Value>) -> Once {
    ONCE.with_borrow_mut(|all| all.entry(identifier.into()).or_default().clone())
}
/// Forgets a value, so that it is generated again.
pub fn stop_once(identifier: impl Into<Value>) {
    ONCE.with_borrow_mut(|all| all.remove(&identifier.into()));
}
/// Generates a value on first use, and returns the same value from then on.
///
/// ```
/// use ash::generator::{Gen, GeneratorOpts, changeset_generator, generate, once};
/// use ash::prelude::*;
/// # resource! {
/// #     pub Author, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
/// #     actions { defaults [:read, create: :*] }
/// # }
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id }
/// #     relationships { belongs_to :author, Author, public?: true }
/// #     actions { defaults [:read, create: [:author_id]] }
/// # }
/// # domain! { pub Blog; resources { resource Author  resource Post } }
///
/// fn author() -> Gen<Changeset> {
///     changeset_generator(Author, "create", GeneratorOpts::new())
/// }
/// /// All posts have the same author, unless the test chooses one.
/// fn post(overrides: Map) -> Gen<Changeset> {
///     let author_id = once("default_author", || generate(author()).unwrap().value("id"));
///     let opts = GeneratorOpts::new().defaults(map! { author_id: author_id }).overrides(overrides);
///     changeset_generator(Post, "create", opts)
/// }
///
/// # fn main() -> ash::Result<()> {
/// assert_eq!(generate(post(map! {}))?["author_id"], generate(post(map! {}))?["author_id"]);
/// # Ok(())
/// # }
/// ```
pub fn once<V: Into<Value>>(
    identifier: impl Into<Value>,
    f: impl Fn() -> V + Send + Sync + 'static,
) -> Gen {
    once_of(initialize_once(identifier), f)
}
/// [`once`] for a state created with [`initialize_once`].
pub fn once_of<V: Into<Value>>(state: Once, f: impl Fn() -> V + Send + Sync + 'static) -> Gen {
    Gen::repeatedly(move || state.get(|| f().into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list;

    #[test]
    fn sequences_continue_by_name() {
        let first = sequence("sequence_test", |i| format!("a{i}"));
        assert_eq!(first.sample_many(2), vec![Value::from("a0"), "a1".into()]);
        let second = sequence("sequence_test", |i| i);
        assert_eq!(second.sample(), Value::from(2));
        assert_eq!(next_in_sequence("sequence_test", |i| i * 10), Value::from(30));
        stop_sequence("sequence_test");
        assert_eq!(next_in_sequence("sequence_test", |i| i), Value::from(0));
    }

    #[test]
    fn sequences_can_have_any_state() {
        let doubling = sequence_with(
            "doubling",
            |state| list![state],
            |state| Value::from(state.and_then(Value::as_int).map_or(1, |i| i * 2)),
        );
        assert_eq!(doubling.sample_many(3), vec![list![1], list![2], list![4]]);
    }

    #[test]
    fn values_are_generated_once() {
        let counter = || next_in_sequence("once_counter", |i| i);
        let generator = once("once_test", counter);
        assert_eq!(generator.sample_many(3), vec![Value::from(0); 3]);
        assert_eq!(once("once_test", counter).sample(), Value::from(0));
        stop_once("once_test");
        assert_eq!(once("once_test", counter).sample(), Value::from(1));
    }

    #[test]
    fn state_can_be_shared_with_threads() {
        let state = initialize_sequence("shared");
        let handle = std::thread::spawn(move || sequence_of(state, |v| v, increment).sample());
        assert_eq!(handle.join().unwrap(), Value::from(0));
        assert_eq!(next_in_sequence("shared", |i| i), Value::from(1));
    }
}
