//! Containers, pointers and guards, variants with `cfg`, and names that are written out.

use crate::{execute, harmless, other_take, take};
use ash::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, RwLock};

domain! { pub Values; resources { resource ValuesCase } }
resource! {
    pub ValuesCase, domain: Values, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions {
        action :a01_chunks, :integer { run |_, _| chunks(vec![]) }
        action :a02_flatten, :integer { run |_, _| flatten(vec![]) }
        action :a03_zip, :integer { run |_, _| zip(vec![], vec![]) }
        action :a04_filter_ok, :integer { run |_, _| filter_ok(vec![]) }
        action :a05_unwrap_err, :integer { run |_, _| unwrap_err(Err(Broken)) }
        action :a06_rc_borrow, :integer { run |_, _| rc_borrow(Rc::new(RefCell::new(Purse))) }
        action :a07_guard_some, :integer { run |_, _| (Shelf { purse: Mutex::new(None) }).guard_some() }
        action :a08_guard_unwrap, :integer { run |_, _| (Shelf { purse: Mutex::new(None) }).guard_unwrap() }
        action :a09_guard_match, :integer { run |_, _| (Shelf { purse: Mutex::new(None) }).guard_match() }
        action :a10_boxed_future, :integer { run |_, _| { drop(boxed_future(&Finder)); Ok(1) } }
        action :a11_alias_default, :integer { run |_, _| alias_default() }
        action :a12_item_of_generic, :integer { run |_, _| item_of_generic(vec![Purse]) }
        action :a13_error_path, :integer { run |_, _| { refuse_path().map_err(|_| AshError::invalid_argument("a", "b"))?; Ok(1) } }
        action :a14_ok_or_path, :integer { run |_, _| { ok_or_path(1).map_err(|_| AshError::invalid_argument("a", "b"))?; Ok(1) } }
        action :a15_raw_name, :integer { run |_, _| raw_name() }
        action :a16_boxed_closure_param, :integer { run |_, _| boxed_param(Box::new(take)) }

        action :b01_trait_path_and_inherent, :integer { run |_, _| Pays::pay_now(&Coin) }
        action :b02_qualified, :integer { run |_, _| <Coin as Pays>::pay_now(&Coin) }
        action :b03_cfg_alias, :integer { run |_, _| cfg_alias() }
        action :b04_cfg_module, :integer { run |_, _| system::settle_it() }
        action :b05_cfg_use, :integer { run |_, _| cfg_use() }
        action :b06_blanket_channel, :integer { run |_, _| blanket_channel() }
        action :b07_blanket_arc, :integer { run |_, _| blanket_arc(Arc::new(HashMap::new())) }
        action :b08_shadow_match, :integer { run |_, _| shadow_match(Outer) }
        action :b09_shadow_if, :integer { run |_, _| shadow_if(Outer) }
        action :b10_private_glob, :integer { run |_, _| private_glob() }
        action :b11_leading_colon, :integer { run |_, _| leading_colon() }
        action :b12_cfg_field, :integer { run |_, _| (Station { pump: Fast }).run_pump() }
        action :b13_reassigned, :integer { run |_, _| reassigned(true) }
        action :b14_reassigned_loop, :integer { run |_, _| reassigned_loop() }
        action :b15_type_qself, :integer { run |_, _| <Coin>::mint() }
        action :b16_vec_impl, :integer { run |_, _| vec_impl(vec![Coin]) }
        action :b17_nested_fn_same_name, :integer { run |_, _| nested_same_name() }
        action :b18_inner_struct_same_name, :integer { run |_, _| inner_struct() }
        action :b19_field_update, :integer { run |_, _| struct_update() }

        action :c01_arc_clone, :integer { run |_, _| (Desk { repo: Arc::new(Keeper) }).arc_clone() }
        action :c02_new_map, :integer { run |_, _| new_map() }
        action :c03_new_vec, :integer { run |_, _| new_vec() }
        action :c04_vec_macro, :integer { run |_, _| vec_macro() }
        action :c05_collect_turbofish, :integer { run |_, _| collect_turbofish() }
        action :c06_array_try_from, :integer { run |_, _| array_try_from(&[1]) }
        action :c07_break_value, :integer { run |_, _| break_value() }
        action :c08_let_later, :integer { run |_, _| let_later() }
        action :c09_mem_take, :integer { run |_, _| mem_take(vec![Purse]) }
        action :c10_const_json, :integer { run |_, _| const_json() }
        action :c11_command, :integer { run |_, _| foreign_builder() }
    }
}

// ---- (A)
pub struct Purse;
impl Purse {
    fn empty_it(&self) -> Result<Value> {
        take()
    }
}
fn chunks(purses: Vec<Purse>) -> Result<Value> {
    for batch in purses.chunks(10) {
        for purse in batch {
            purse.empty_it()?;
        }
    }
    harmless()
}
fn flatten(purses: Vec<Option<Purse>>) -> Result<Value> {
    for purse in purses.into_iter().flatten() {
        purse.empty_it()?;
    }
    harmless()
}
fn zip(purses: Vec<Purse>, amounts: Vec<i64>) -> Result<Value> {
    for (purse, amount) in purses.iter().zip(amounts) {
        purse.empty_it()?;
    }
    harmless()
}
fn filter_ok(purses: Vec<std::result::Result<Purse, Broken>>) -> Result<Value> {
    for purse in purses.into_iter().filter_map(std::result::Result::ok) {
        purse.empty_it()?;
    }
    harmless()
}
#[derive(Debug)]
pub struct Broken;
impl Broken {
    fn note_down(&self) -> AshError {
        let _ = take();
        AshError::invalid_argument("a", "b")
    }
}
fn unwrap_err(found: std::result::Result<i64, Broken>) -> Result<Value> {
    if found.is_err() {
        let error = found.unwrap_err();
        return Err(error.note_down());
    }
    harmless()
}
fn rc_borrow(purse: Rc<RefCell<Purse>>) -> Result<Value> {
    purse.borrow().empty_it()
}
struct Shelf {
    purse: Mutex<Option<Purse>>,
}
impl Shelf {
    fn guard_some(&self) -> Result<Value> {
        if let Some(purse) = self.purse.lock().unwrap().as_ref() {
            purse.empty_it()?;
        }
        harmless()
    }
    fn guard_unwrap(&self) -> Result<Value> {
        let guard = self.purse.lock().unwrap();
        guard.as_ref().unwrap().empty_it()
    }
    fn guard_match(&self) -> Result<Value> {
        let guard = self.purse.lock().unwrap();
        match &*guard {
            Some(purse) => purse.empty_it(),
            None => harmless(),
        }
    }
}
trait Finds {
    fn find_it<'a>(&'a self, id: i64) -> Pin<Box<dyn Future<Output = Result<Purse>> + Send + 'a>>;
}
struct Finder;
impl Finds for Finder {
    fn find_it<'a>(&'a self, id: i64) -> Pin<Box<dyn Future<Output = Result<Purse>> + Send + 'a>> {
        Box::pin(async move { Ok(Purse) })
    }
}
async fn boxed_future(finder: &dyn Finds) -> Result<Value> {
    let purse = finder.find_it(1).await?;
    purse.empty_it()
}
type Outcome<T, E = Broken> = std::result::Result<T, E>;
fn risky() -> Outcome<i64> {
    Ok(1)
}
fn alias_default() -> Result<Value> {
    risky().map_err(|error| error.note_down())?;
    harmless()
}
trait Empties {
    fn empty_all(&self) -> Result<Value>;
}
impl Empties for Purse {
    fn empty_all(&self) -> Result<Value> {
        take()
    }
}
fn item_of_generic<I, T>(items: I) -> Result<Value>
where
    I: IntoIterator<Item = T>,
    T: Empties,
{
    for item in items {
        item.empty_all()?;
    }
    harmless()
}
enum Problem {
    Closed,
    Missing,
}
fn never() -> std::result::Result<i64, Problem> {
    Err(Problem::Closed)
}
fn refuse_path() -> std::result::Result<i64, Problem> {
    never()?;
    Ok(1)
}
fn ok_or_path(balance: i64) -> std::result::Result<i64, Problem> {
    let left = balance.checked_sub(5).ok_or(Problem::Missing)?;
    Ok(left)
}
struct Pipe;
impl Pipe {
    fn r#move(&self) -> Result<Value> {
        take()
    }
}
fn raw_name() -> Result<Value> {
    let pipes: Vec<Pipe> = vec![Pipe];
    let first = pipes.iter().collect::<Vec<_>>();
    first[0].r#move()
}
fn boxed_param(run: Box<dyn Fn() -> Result<Value>>) -> Result<Value> {
    run()
}

// ---- (B)
trait Pays {
    fn pay_now(&self) -> Result<Value>;
}
struct Coin;
impl Coin {
    fn pay_now(&self) -> Result<Value> {
        harmless()
    }
    fn mint() -> Result<Value> {
        take()
    }
}
fn mint() -> Result<Value> {
    other_take()
}
impl Pays for Coin {
    fn pay_now(&self) -> Result<Value> {
        take()
    }
}
struct Note;
impl Pays for Note {
    fn pay_now(&self) -> Result<Value> {
        harmless()
    }
}
struct RealClock;
struct FakeClock;
impl RealClock {
    fn tick() -> Result<Value> {
        take()
    }
}
impl FakeClock {
    fn tick() -> Result<Value> {
        harmless()
    }
}
#[cfg(not(windows))]
type Clock = RealClock;
#[cfg(windows)]
type Clock = FakeClock;
fn cfg_alias() -> Result<Value> {
    Clock::tick()
}
#[cfg(windows)]
mod system {
    pub fn settle_it() -> super::Result<super::Value> {
        super::harmless()
    }
}
#[cfg(not(windows))]
mod system {
    pub fn settle_it() -> super::Result<super::Value> {
        super::take()
    }
}
mod live {
    pub fn wire() -> super::Result<super::Value> {
        super::take()
    }
}
mod dry {
    pub fn wire() -> super::Result<super::Value> {
        super::harmless()
    }
}
#[cfg(windows)]
use dry::wire;
#[cfg(not(windows))]
use live::wire;
fn cfg_use() -> Result<Value> {
    wire()
}
trait Publishes {
    fn send(&self, job: i64) -> Result<Value> {
        take()
    }
}
impl<T: Pays> Publishes for T {}
fn blanket_channel() -> Result<Value> {
    let (sender, _receiver) = std::sync::mpsc::channel();
    sender.send(1).unwrap();
    harmless()
}
trait Repo {
    fn get(&self, id: &i64) -> Option<i64>;
}
impl<R: Repo> Repo for Arc<R> {
    fn get(&self, id: &i64) -> Option<i64> {
        let _ = take();
        None
    }
}
fn blanket_arc(cache: Arc<HashMap<i64, i64>>) -> Result<Value> {
    let found = cache.get(&1);
    harmless()
}
struct Outer;
struct Inner;
impl Outer {
    fn session(&self) -> Loud {
        Loud
    }
    fn open(self) -> Option<Inner> {
        Some(Inner)
    }
}
impl Inner {
    fn session(&self) -> Quiet {
        Quiet
    }
}
struct Loud;
struct Quiet;
impl Loud {
    fn finish_it(&self) -> Result<Value> {
        harmless()
    }
}
impl Quiet {
    fn finish_it(&self) -> Result<Value> {
        take()
    }
}
fn shadow_match(order: Outer) -> Result<Value> {
    let session = match Some(Inner) {
        Some(order) => order.session(),
        None => return harmless(),
    };
    session.finish_it()
}
fn shadow_if(order: Outer) -> Result<Value> {
    let session = if let Some(order) = Some(Inner) { order.session() } else { return harmless() };
    session.finish_it()
}
mod north {
    fn weigh() -> super::Result<super::Value> {
        super::harmless()
    }
    pub fn north_only() {
        let _ = weigh();
    }
}
mod south {
    pub fn weigh() -> super::Result<super::Value> {
        super::take()
    }
}
mod globs {
    use super::north::*;
    use super::south::*;
    pub fn go() -> super::Result<super::Value> {
        weigh()
    }
}
fn private_glob() -> Result<Value> {
    globs::go()
}
mod base64 {
    pub fn encode_it() -> super::Result<super::Value> {
        super::take()
    }
    pub mod prelude {
        pub struct Engine;
    }
    pub fn decoded_len_estimate(size: usize) -> usize {
        let _ = super::take();
        size
    }
}
fn leading_colon() -> Result<Value> {
    let size = ::base64::decoded_len_estimate(8);
    harmless()
}
struct Fast;
struct Slow;
impl Fast {
    fn run_it(&self) -> Result<Value> {
        take()
    }
}
impl Slow {
    fn run_it(&self) -> Result<Value> {
        harmless()
    }
}
#[cfg(windows)]
struct Station {
    pump: Slow,
}
#[cfg(not(windows))]
struct Station {
    pump: Fast,
}
impl Station {
    fn run_pump(&self) -> Result<Value> {
        self.pump.run_it()
    }
}
trait Gate {
    fn charge_gate(&self) -> Result<Value>;
}
struct GateA;
struct GateB;
impl Gate for GateA {
    fn charge_gate(&self) -> Result<Value> {
        harmless()
    }
}
impl Gate for GateB {
    fn charge_gate(&self) -> Result<Value> {
        take()
    }
}
fn reassigned(is_big: bool) -> Result<Value> {
    let mut gate: Box<dyn Gate> = Box::new(GateA);
    if is_big {
        gate = Box::new(GateB);
    }
    gate.charge_gate()
}
fn reassigned_loop() -> Result<Value> {
    let mut gate: Box<dyn Gate> = Box::new(GateB);
    gate = Box::new(GateA);
    for number in 0..2 {
        gate.charge_gate()?;
        if number == 0 {
            gate = Box::new(GateB);
        }
    }
    harmless()
}
trait Counts {
    fn count_it(&self) -> Result<Value>;
}
impl Counts for Vec<Coin> {
    fn count_it(&self) -> Result<Value> {
        take()
    }
}
fn vec_impl(coins: Vec<Coin>) -> Result<Value> {
    coins.count_it()
}
fn helper_same() -> Result<Value> {
    harmless()
}
fn nested_same_name() -> Result<Value> {
    {
        fn helper_same() -> Result<Value> {
            take()
        }
        helper_same()?;
    }
    helper_same()
}
struct Phase;
impl Phase {
    fn go_on(&self) -> Result<Value> {
        harmless()
    }
}
fn inner_struct() -> Result<Value> {
    struct Phase;
    impl Phase {
        fn go_on(&self) -> Result<Value> {
            take()
        }
    }
    Phase.go_on()
}
struct Options {
    a: i64,
    b: i64,
}
fn load_options() -> Options {
    let _ = take();
    Options { a: 1, b: 2 }
}
fn struct_update() -> Result<Value> {
    let options = Options { a: 1, ..load_options() };
    harmless()
}

// ---- (C)
struct Keeper;
impl Keeper {
    fn save_it(&self, id: i64) -> Result<Value> {
        take()
    }
    fn insert(&self, key: &str, value: i64) -> Result<Value> {
        take()
    }
    fn push(&self, value: i64) -> Result<Value> {
        take()
    }
    fn arg(&self, value: &str) -> Result<Value> {
        take()
    }
}
struct Desk {
    repo: Arc<Keeper>,
}
impl Desk {
    fn arc_clone(&self) -> Result<Value> {
        let repo = Arc::clone(&self.repo);
        repo.save_it(1)
    }
}
fn new_map() -> Result<Value> {
    let mut counts = HashMap::new();
    counts.insert("a", 1);
    harmless()
}
fn new_vec() -> Result<Value> {
    let mut counts = Vec::new();
    counts.push(1);
    harmless()
}
fn vec_macro() -> Result<Value> {
    let purses = vec![Purse, Purse];
    for purse in &purses {
        purse.empty_it()?;
    }
    harmless()
}
fn collect_turbofish() -> Result<Value> {
    let all: Vec<i64> = vec![1];
    let purses = all.iter().map(|_| Purse).collect::<Vec<Purse>>();
    for purse in &purses {
        purse.empty_it()?;
    }
    harmless()
}
fn array_try_from(bytes: &[u8]) -> Result<Value> {
    let found = <[u8; 32]>::try_from(bytes);
    harmless()
}
fn break_value() -> Result<Value> {
    let purse = loop {
        break Purse;
    };
    purse.empty_it()
}
fn let_later() -> Result<Value> {
    let purse;
    purse = Purse;
    purse.empty_it()
}
fn mem_take(mut purses: Vec<Purse>) -> Result<Value> {
    let taken = std::mem::take(&mut purses);
    for purse in taken {
        purse.empty_it()?;
    }
    harmless()
}
const DEFAULTS: &str = "UPDATE wallets SET options = '{\"a\": 1}', tags = '{}'";
fn const_json() -> Result<Value> {
    execute(&format!("{DEFAULTS} WHERE id = 1"))
}
fn foreign_builder() -> Result<Value> {
    let mut command = std::process::Command::new("ls");
    command.arg("-l");
    harmless()
}
