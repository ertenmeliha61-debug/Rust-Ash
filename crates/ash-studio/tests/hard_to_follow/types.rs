//! Types and closures, where the method of another type is close.

use crate::{execute, take};
use ash::prelude::*;
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};

domain! { pub Office; resources { resource Desk } }
resource! {
    pub Desk, domain: Office, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions {
        // C: nothing here should have a mark
        action :c01_word_lock, :integer { run |_, _| { let _ = json!({ "lock": true, "refresh": 1 }); Ok(1) } }
        action :c02_refresh_text, :integer { run |_, _| { log("Refresh token expired"); Ok(1) } }
        action :c03_select_text, :integer { run |_, _| { log("Select a wallet from the list"); Ok(1) } }
        action :c04_select_1, :integer { run |_, _| execute("SELECT 1") }
        action :c05_delete_text, :integer { run |_, _| { log(&format!("DELETE is not allowed for {}", 1)); Ok(1) } }
        action :c06_update_text, :integer { run |_, _| { log("Update the settings before you set a limit"); Ok(1) } }
        action :c07_json_get, :integer { run |_, _| json_get(&json!({ "a": { "b": 1 } })) }
        action :c08_budget, :integer { run |_, _| { table_a(1); table_a(2); table_a(3); table_a(4); take() } }
        action :c09_extractor, :integer { run |_, _| extractor(axum::extract::State(App { slot: Slot })) }
        action :c10_supertrait, :integer { run |_, _| supertrait(&Slot) }
        action :c11_lock_vec, :integer { run |_, _| (Jobs { waiting: Mutex::new(vec![Slot]) }).run_all() }
        action :c12_question_mark, :integer { run |_, _| execute("UPDATE wallets SET energy = ? WHERE id = ?") }
        // B: what is shown is not what runs
        action :b01_option_take, :integer { run |_, _| (Holder { slot: Mutex::new(Some(Slot)) }).clear() }
        action :b02_map_err, :integer { run |_, _| map_err() }
        action :b03_fold, :integer { run |_, _| fold(vec![(Slot, 1)]) }
        action :b04_send, :integer { run |_, _| { let (to, _from) = std::sync::mpsc::sync_channel(1); send(&to) } }
        action :b05_target, :integer { run |_, _| Order.drain() }
        // A: more
        action :a51_from_str, :integer { run |_, _| { let coupon = "x".parse::<Coupon>()?; Ok(coupon.0) } }
        action :a52_number_extension, :integer { run |_, _| { let amount = 100; amount.debit() } }
        // Controls for round one
        action :k36_named_function, :integer { run named_function }
        action :k42_borrow_mut_take, :integer { run |_, _| (Cellar { slot: RefCell::new(Some(Slot)) }).finish() }
        action :k46_without_glob, :integer { run |_, _| without_glob(&PlainService) }
    }
}
fn log(_: &str) {}
fn harmless() -> Result<Value> {
    Ok(1.into())
}
struct Settings;
impl Settings {
    fn get(&self, key: &str) -> Result<Value> {
        execute("SELECT value FROM settings WHERE key = $1")
    }
}
fn json_get(body: &Json) -> Result<Value> {
    let number = body.get("a").and_then(|inner| inner.get("b")).and_then(|inner| inner.as_i64());
    Ok(number.unwrap_or(0).into())
}
fn table_a(x: i64) -> i64 {
    let y0 = x + 1;
    let y1 = y0 * 1 + 1;
    let y2 = y1 * 2 + 1;
    let y3 = y2 * 3 + 1;
    let y4 = y3 * 4 + 1;
    let y5 = y4 * 5 + 1;
    let y6 = y5 * 6 + 1;
    let y7 = y6 * 7 + 1;
    let y8 = y7 * 8 + 1;
    let y9 = y8 * 9 + 1;
    let y10 = y9 * 10 + 1;
    let y11 = y10 * 11 + 1;
    let y12 = y11 * 12 + 1;
    let y13 = y12 * 13 + 1;
    let y14 = y13 * 14 + 1;
    let y15 = y14 * 15 + 1;
    let y16 = y15 * 16 + 1;
    let y17 = y16 * 17 + 1;
    let y18 = y17 * 18 + 1;
    let y19 = y18 * 19 + 1;
    let y20 = y19 * 20 + 1;
    let y21 = y20 * 21 + 1;
    let y22 = y21 * 22 + 1;
    let y23 = y22 * 23 + 1;
    let y24 = y23 * 24 + 1;
    let y25 = y24 * 25 + 1;
    let y26 = y25 * 26 + 1;
    let y27 = y26 * 27 + 1;
    let y28 = y27 * 28 + 1;
    let y29 = y28 * 29 + 1;
    let y30 = y29 * 30 + 1;
    let y31 = y30 * 31 + 1;
    let y32 = y31 * 32 + 1;
    let y33 = y32 * 33 + 1;
    let y34 = y33 * 34 + 1;
    let y35 = y34 * 35 + 1;
    let y36 = y35 * 36 + 1;
    let y37 = y36 * 37 + 1;
    let y38 = y37 * 38 + 1;
    let y39 = y38 * 39 + 1;
    let y40 = y39 * 40 + 1;
    let y41 = y40 * 41 + 1;
    let y42 = y41 * 42 + 1;
    let y43 = y42 * 43 + 1;
    let y44 = y43 * 44 + 1;
    let y45 = y44 * 45 + 1;
    let y46 = y45 * 46 + 1;
    let y47 = y46 * 47 + 1;
    let y48 = y47 * 48 + 1;
    let y49 = y48 * 49 + 1;
    let y50 = y49 * 50 + 1;
    let y51 = y50 * 51 + 1;
    let y52 = y51 * 52 + 1;
    let y53 = y52 * 53 + 1;
    let y54 = y53 * 54 + 1;
    let y55 = y54 * 55 + 1;
    let y56 = y55 * 56 + 1;
    let y57 = y56 * 57 + 1;
    let y58 = y57 * 58 + 1;
    let y59 = y58 * 59 + 1;
    let y60 = y59 * 60 + 1;
    let y61 = y60 * 61 + 1;
    let y62 = y61 * 62 + 1;
    let y63 = y62 * 63 + 1;
    let y64 = y63 * 64 + 1;
    let y65 = y64 * 65 + 1;
    let y66 = y65 * 66 + 1;
    let y67 = y66 * 67 + 1;
    let y68 = y67 * 68 + 1;
    let y69 = y68 * 69 + 1;
    let y70 = y69 * 70 + 1;
    let y71 = y70 * 71 + 1;
    let y72 = y71 * 72 + 1;
    let y73 = y72 * 73 + 1;
    let y74 = y73 * 74 + 1;
    let y75 = y74 * 75 + 1;
    let y76 = y75 * 76 + 1;
    let y77 = y76 * 77 + 1;
    let y78 = y77 * 78 + 1;
    let y79 = y78 * 79 + 1;
    let y80 = y79 * 80 + 1;
    let y81 = y80 * 81 + 1;
    let y82 = y81 * 82 + 1;
    let y83 = y82 * 83 + 1;
    let y84 = y83 * 84 + 1;
    let y85 = y84 * 85 + 1;
    let y86 = y85 * 86 + 1;
    let y87 = y86 * 87 + 1;
    let y88 = y87 * 88 + 1;
    let y89 = y88 * 89 + 1;
    let y90 = y89 * 90 + 1;
    let y91 = y90 * 91 + 1;
    let y92 = y91 * 92 + 1;
    let y93 = y92 * 93 + 1;
    let y94 = y93 * 94 + 1;
    let y95 = y94 * 95 + 1;
    let y96 = y95 * 96 + 1;
    let y97 = y96 * 97 + 1;
    let y98 = y97 * 98 + 1;
    let y99 = y98 * 99 + 1;
    let y100 = y99 * 100 + 1;
    let y101 = y100 * 101 + 1;
    let y102 = y101 * 102 + 1;
    let y103 = y102 * 103 + 1;
    let y104 = y103 * 104 + 1;
    let y105 = y104 * 105 + 1;
    let y106 = y105 * 106 + 1;
    let y107 = y106 * 107 + 1;
    let y108 = y107 * 108 + 1;
    let y109 = y108 * 109 + 1;
    let y110 = y109 * 110 + 1;
    y110
}
pub struct Slot;
impl Slot {
    /// Takes the money of the slot.
    fn take(&self) -> Result<Value> {
        take()
    }
    fn save(&self) -> Result<Value> {
        take()
    }
    fn run(&self) -> Result<Value> {
        harmless()?;
        take()
    }
}
#[derive(Clone)]
struct App {
    slot: Arc0,
}
type Arc0 = Slot;
impl Clone for Slot {
    fn clone(&self) -> Slot {
        Slot
    }
}
fn extractor(axum::extract::State(app): axum::extract::State<App>) -> Result<Value> {
    app.slot.run()
}
trait Base {
    fn close_it(&self) -> Result<Value>;
}
trait Purse: Base {}
impl Base for Slot {
    fn close_it(&self) -> Result<Value> {
        take()
    }
}
impl Purse for Slot {}
fn supertrait(purse: &dyn Purse) -> Result<Value> {
    purse.close_it()
}
struct Jobs {
    waiting: Mutex<Vec<Slot>>,
}
impl Jobs {
    fn run_all(&self) -> Result<Value> {
        for job in self.waiting.lock().unwrap().iter() {
            job.run()?;
        }
        harmless()
    }
}
struct Holder {
    slot: Mutex<Option<Slot>>,
}
impl Holder {
    fn clear(&self) -> Result<Value> {
        let _old = self.slot.lock().unwrap().take();
        harmless()
    }
}
struct Failure;
impl Failure {
    fn save(&self) -> AshError {
        AshError::invalid_argument("points", "is wrong")
    }
}
fn load() -> std::result::Result<Slot, Failure> {
    Err(Failure)
}
fn map_err() -> Result<Value> {
    load().map_err(|failure| failure.save())?;
    harmless()
}
struct Total(i64);
impl Total {
    fn take(self, number: i64) -> Total {
        Total(self.0 + number)
    }
}
fn fold(slots: Vec<(Slot, i64)>) -> Result<Value> {
    let total = slots.iter().fold(Total(0), |total, (_, number)| total.take(*number));
    Ok(total.0.into())
}
struct Email;
impl Email {
    fn send(&self) -> Result<Value> {
        take()
    }
}
fn send(to: &SyncSender<Email>) -> Result<Value> {
    let _ = to.send(Email);
    harmless()
}
trait Convert {
    type Target;
}
struct Order;
impl Convert for Order {
    type Target = Tank;
}
struct Tank;
impl Tank {
    fn drain(&self) -> Result<Value> {
        take()
    }
}
trait Drain {
    fn drain(&self) -> Result<Value> {
        harmless()
    }
}
impl<T: Convert> Drain for T {}
struct Coupon(i64);
impl std::str::FromStr for Coupon {
    type Err = AshError;
    fn from_str(_: &str) -> Result<Coupon> {
        take()?;
        Ok(Coupon(1))
    }
}
trait Debit {
    fn debit(&self) -> Result<Value>;
}
impl Debit for i64 {
    fn debit(&self) -> Result<Value> {
        take()
    }
}
trait InputExt {
    fn charge_input(&self) -> Result<Value>;
}
impl InputExt for ActionInput {
    fn charge_input(&self) -> Result<Value> {
        take()
    }
}
fn named_function(input: &ActionInput, _: &Context) -> Result<Value> {
    input.charge_input()
}
impl Slot {
    fn close(self) -> Result<Value> {
        take()
    }
}
struct Cellar {
    slot: RefCell<Option<Slot>>,
}
impl Cellar {
    fn finish(&self) -> Result<Value> {
        if let Some(slot) = self.slot.borrow_mut().take() {
            return slot.close();
        }
        harmless()
    }
}
mod plain_models {
    pub struct Invoice;
}
mod plain_services {
    pub struct PlainService;
    impl PlainService {
        pub fn drain(&self) -> super::Result<super::Value> {
            super::take()
        }
    }
}
use plain_models::*;
use plain_services::*;
fn without_glob(service: &PlainService) -> Result<Value> {
    service.drain()
}

domain! { pub Round; resources { resource Circle } }
resource! { pub Circle, domain: Round, data_layer: Ets; attributes { uuid_primary_key :id } actions { action :go, :integer { run |_, _| { let _ = Money(1).to_string(); Ok(1) } } } }
trait Exchange {
    type Target;
    fn exchange(&self) -> Self::Target;
}
struct Money(i64);
impl Exchange for Money {
    type Target = Money;
    fn exchange(&self) -> Money {
        Money(self.0)
    }
}
impl std::fmt::Display for Money {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
