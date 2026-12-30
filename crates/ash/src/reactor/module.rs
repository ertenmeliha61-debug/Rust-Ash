//! Reactors as items: what [`reactor!`](crate::reactor!) defines, and references to them.

use super::{Builder, Reactor};
use crate::Result;
use crate::error::ErrorKind;
use std::cell::RefCell;
use std::sync::{LazyLock, OnceLock};

/// Implemented by the marker types that [`reactor!`](crate::reactor!) defines.
pub trait ReactorModule {
    /// The definition, built on first use. Panics when the definition is invalid.
    fn reactor() -> Reactor {
        crate::resource::unwrap_definition(std::any::type_name::<Self>(), Self::try_reactor())
    }
    /// The definition, or the errors in it.
    fn try_reactor() -> Result<Reactor>;
}

/// A reactor, or the marker type of one that is built on first use.
#[derive(Clone)]
pub enum ReactorRef {
    Reactor(Reactor),
    Lazy(fn() -> Result<Reactor>),
    Static(&'static LazyLock<Reactor>),
}
impl ReactorRef {
    pub fn get(&self) -> Result<Reactor> {
        match self {
            ReactorRef::Reactor(reactor) => Ok(reactor.clone()),
            ReactorRef::Lazy(build) => build(),
            ReactorRef::Static(reactor) => Ok(Reactor::clone(reactor)),
        }
    }
}
impl From<Reactor> for ReactorRef {
    fn from(reactor: Reactor) -> Self {
        ReactorRef::Reactor(reactor)
    }
}
impl From<&Reactor> for ReactorRef {
    fn from(reactor: &Reactor) -> Self {
        ReactorRef::Reactor(reactor.clone())
    }
}
impl From<&'static LazyLock<Reactor>> for ReactorRef {
    fn from(reactor: &'static LazyLock<Reactor>) -> Self {
        ReactorRef::Static(reactor)
    }
}
impl<M: ReactorModule> From<M> for ReactorRef {
    fn from(_: M) -> Self {
        ReactorRef::Lazy(M::try_reactor)
    }
}

thread_local! {
    /// The reactors this thread is building, to notice when they contain each other.
    static BUILDING: RefCell<Vec<&'static str>> = const { RefCell::new(vec![]) };
}
/// Removes the innermost entry of [`BUILDING`], also after a panic.
struct Building;
impl Drop for Building {
    fn drop(&mut self) {
        BUILDING.with_borrow_mut(Vec::pop);
    }
}
/// Builds a reactor once. No lock is held meanwhile, so that reactors that contain each other are an
/// error and not a deadlock.
pub fn build_once(
    built: &'static OnceLock<Result<Reactor>>,
    name: &'static str,
    definition: fn() -> Result<Builder>,
) -> Result<Reactor> {
    if let Some(built) = built.get() {
        return built.clone();
    }
    let around = BUILDING.with_borrow(Clone::clone);
    if let Some(start) = around.iter().position(|other| *other == name) {
        let path = around[start..].iter().chain([&name]).copied().collect::<Vec<_>>().join(" -> ");
        let message = format!("a reactor can not contain itself: {path}");
        return Err(crate::AshError::new(ErrorKind::InvalidDsl).message(message));
    }
    BUILDING.with_borrow_mut(|building| building.push(name));
    let _building = Building;
    let result = definition().and_then(|builder| Ok(builder.build()?));
    built.get_or_init(|| result).clone()
}
