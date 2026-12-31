//! Ways to write a call. Every one is on a line of its own, and the tests look for the text of that line.

mod a;
mod till;

use a::pay;
use a::settle as finish;
use till::{Desk, Purse, Till};

static TILL: Till = Till;

macro_rules! charge {
    ($till:expr) => {
        $till.take() + pay()
    };
}
macro_rules! twice {
    ($($inner:tt)*) => {
        ($($inner)*) + ($($inner)*)
    };
}
/// The index says nothing about what is given to it.
macro_rules! ignored {
    ($($inner:tt)*) => {
        0
    };
}

fn new_till() -> Till {
    Till
}
fn variable() -> u32 {
    let drawer = Till;
    drawer.take()
}
fn parameter(given: &Till) -> u32 {
    given.take()
}
fn trait_object(purse: &dyn Purse) -> u32 {
    purse.give()
}

pub fn all(desk: &Desk) -> u32 {
    let mut sum = variable() + parameter(&TILL) + trait_object(&TILL);
    sum += desk.till.take();
    sum += new_till().take();
    sum += TILL.take();
    sum += pay();
    sum += finish();
    sum += u32::from("돈".is_empty()) + desk.open();
    sum += u32::from("💰".is_empty()) + desk.take() + TILL.take();
    sum += charge!(desk.till);
    sum += twice!(TILL.take());
    sum += ignored!(TILL.take()) + desk.take();
    sum += TILL.clone().take();
    let pay = pay();
    sum.max(pay)
}
