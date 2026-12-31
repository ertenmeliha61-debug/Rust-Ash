//! What comes out of maps, options and closures, and how a call is refused.

use ash::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};

domain! { pub Places; resources { resource PlacesCase } }
resource! {
    pub PlacesCase, domain: Places, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions {
        action :a20_map_next, :integer { run |_, _| map_next(&HashMap::new()) }
        action :a21_map_max, :integer { run |_, _| map_max(&HashMap::new()) }
        action :a22_map_index, :integer { run |_, _| map_index(&HashMap::new()) }
        action :a23_slice_index, :integer { run |_, _| slice_index(&[Purse]) }
        action :a24_err_into, :integer { run |_, _| err_into() }
        action :a25_ok_or_else_path, :integer { run |_, _| ok_or_else_path(1) }
        action :a26_map_err_refusal, :integer { run |_, _| map_err_refusal("x") }
        action :a27_assert, :integer { run |_, _| assert_it(1) }
        action :a28_boxed_find, :integer { run |_, _| { drop((Office { store: Arc::new(PgStore) }).ship(1)); Ok(1) } }
        action :a29_arc_option, :integer { run |_, _| arc_option(Arc::new(Some(Purse))) }
        action :a30_box_result, :integer { run |_, _| match_guard(&RwLock::new(Some(Purse))) }
        action :a31_vec_opt_iter, :integer { run |_, _| split(vec![Purse]) }
        action :a32_max_by, :integer { run |_, _| max_by(vec![Purse]) }
        action :a33_generic_bound_item, :integer { run |_, _| all_of(vec![Purse].into_iter()) }
        action :a34_entry_modify, :integer { run |_, _| option_insert() }
        action :a35_iter_flatten_map, :integer { run |_, _| nested(&[vec![Purse]]) }
        action :a36_select, :integer { run |_, _| while_pop(vec![Purse]) }
        action :a37_alias_no_param, :integer { run |_, _| (Room { purse: Default::default() }).go_room() }
        action :a38_alias_new, :integer { run |_, _| alias_new() }
        action :a39_into_boxed, :integer { run |_, _| boxed_slice(vec![Purse]) }
        action :a40_loop_reassign, :integer { run |_, _| state_step() }
        action :a41_field_trait_generic, :integer { run |_, _| (Wrapper { inner: vec![Purse] }).each_wrapped() }

        action :b20_own_later, :integer { run |_, _| { agenda::Later::new(1)?; Ok(1) } }
        action :b21_cfg_fn_field, :integer { run |_, _| Ok(1) }
        action :b22_trait_path_unique, :integer { run |_, _| Seal::seal_it(&Letter) }
        action :b23_ext_on_vec, :integer { run |_, _| ext_first(vec![1]) }
        action :b24_reassign_in_match, :integer { run |_, _| shadow_let() }
        action :b25_deref_star, :integer { run |_, _| deref_star() }
        action :b26_two_traits, :integer { run |_, _| { Stamp::stamp_it(&Letter)?; Ok(1) } }
        action :b27_if_let_chain, :integer { run |_, _| while_shadow() }
        action :b28_option_map_loop, :integer { run |_, _| { Some(Purse).map(|purse| purse.empty_it()); Ok(1) } }
        action :b29_closure_input_shadow, :integer { run |_, _| closure_shadow() }

        action :c20_own_clone, :integer { run |_, _| own_clone(&Clerk) }
        action :c21_closure_to_own, :integer { run |_, _| closure_to_own() }
        action :c22_pure_match, :integer { run |_, _| pure_match(vec![Box::new(1)]) }
        action :c23_error_text, :integer { run |_, _| error_text() }
        action :c24_foreign_new, :integer { run |_, _| foreign_new() }
        action :c25_serde, :integer { run |_, _| from_text("{}") }
        action :c26_tuple_annotation, :integer { run |_, _| Ok(1) }
        action :c27_async_block, :integer { run |_, _| from_block() }
        action :c28_with_capacity, :integer { run |_, _| with_capacity() }
        action :c29_iter_collect_infer, :integer { run |_, _| collect_infer(vec![1]) }
        action :c30_default_annot, :integer { run |_, _| string_new() }
    }
}
fn execute(_: &str) -> Result<Value> {
    Ok(1.into())
}
fn take() -> Result<Value> {
    execute("UPDATE wallets SET energy = 0")
}
fn harmless() -> Result<Value> {
    Ok(1.into())
}
pub struct Purse;
impl Purse {
    fn empty_it(&self) -> Result<Value> {
        take()
    }
}
fn map_next(purses: &HashMap<i64, Purse>) -> Result<Value> {
    if let Some((id, purse)) = purses.iter().next() {
        purse.empty_it()?;
    }
    harmless()
}
fn map_max(purses: &HashMap<i64, Purse>) -> Result<Value> {
    let (id, purse) = purses.iter().max_by_key(|(id, _)| **id).unwrap();
    purse.empty_it()
}
fn map_index(purses: &HashMap<i64, Purse>) -> Result<Value> {
    purses[&1].empty_it()
}
fn slice_index(purses: &[Purse]) -> Result<Value> {
    for purse in &purses[1..] {
        purse.empty_it()?;
    }
    harmless()
}
#[derive(Debug)]
enum Problem {
    Closed,
    Missing,
    Wrong(String),
}
impl From<Problem> for AshError {
    fn from(problem: Problem) -> AshError {
        AshError::invalid_argument("a", "b")
    }
}
fn deny() -> Result<Value> {
    Err(Problem::Closed.into())
}
fn err_into() -> Result<Value> {
    deny()?;
    harmless()
}
fn ok_or_else_path(balance: i64) -> Result<Value> {
    let left = balance.checked_sub(5).ok_or_else(|| Problem::Missing)?;
    harmless()
}
fn map_err_refusal(text: &str) -> Result<Value> {
    let id: i64 = text.parse().map_err(|_| Problem::Wrong(format!("{text} is no number")))?;
    harmless()
}
fn assert_it(balance: i64) -> Result<Value> {
    assert!(balance > 5, "not enough");
    harmless()
}
type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
trait Finds: Send + Sync {
    fn find_one(&self, id: i64) -> Boxed<'_, std::result::Result<Option<Parcel>, Problem>>;
}
struct PgStore;
impl Finds for PgStore {
    fn find_one(&self, id: i64) -> Boxed<'_, std::result::Result<Option<Parcel>, Problem>> {
        Box::pin(async move { Ok(None) })
    }
}
struct Parcel;
impl Parcel {
    fn send_off(&self) -> std::result::Result<i64, Problem> {
        let _ = take();
        Ok(1)
    }
}
struct Office {
    store: Arc<dyn Finds>,
}
impl Office {
    async fn ship(&self, id: i64) -> std::result::Result<i64, Problem> {
        let parcel = self.store.find_one(id).await?.ok_or(Problem::Missing)?;
        parcel.send_off()
    }
}
fn arc_option(purse: Arc<Option<Purse>>) -> Result<Value> {
    if let Some(purse) = purse.as_ref() {
        purse.empty_it()?;
    }
    harmless()
}
fn match_guard(current: &RwLock<Option<Purse>>) -> Result<Value> {
    match current.read().unwrap().as_ref() {
        Some(purse) => purse.empty_it(),
        None => harmless(),
    }
}
fn split(purses: Vec<Purse>) -> Result<Value> {
    if let Some((first, rest)) = purses.split_first() {
        first.empty_it()?;
    }
    harmless()
}
fn max_by(purses: Vec<Purse>) -> Result<Value> {
    match purses.iter().max_by(|a, b| 1.cmp(&2)) {
        Some(purse) => purse.empty_it(),
        None => harmless(),
    }
}
trait Closes {
    fn close_it(&self) -> Result<Value>;
}
impl Closes for Purse {
    fn close_it(&self) -> Result<Value> {
        take()
    }
}
fn all_of<T: Closes, I: Iterator<Item = T>>(items: I) -> Result<Value> {
    for item in items {
        item.close_it()?;
    }
    harmless()
}
fn option_insert() -> Result<Value> {
    let mut slot: Option<Purse> = None;
    let purse = slot.get_or_insert_with(|| Purse);
    purse.empty_it()
}
fn nested(groups: &[Vec<Purse>]) -> Result<Value> {
    groups.iter().flatten().try_for_each(|purse| purse.empty_it().map(|_| ()))?;
    harmless()
}
fn while_pop(mut purses: Vec<Purse>) -> Result<Value> {
    while let Some(purse) = purses.pop() {
        purse.empty_it()?;
    }
    harmless()
}
type Shared<T> = Arc<Mutex<T>>;
#[derive(Default)]
struct Room {
    purse: Shared<Vec<Purse>>,
}
impl Room {
    fn go_room(&self) -> Result<Value> {
        for purse in self.purse.lock().unwrap().iter() {
            purse.empty_it()?;
        }
        harmless()
    }
}
type Own<T> = Arc<T>;
fn alias_new() -> Result<Value> {
    let purse = Own::new(Purse);
    purse.empty_it()
}
fn boxed_slice(purses: Vec<Purse>) -> Result<Value> {
    let purses = purses.into_boxed_slice();
    for purse in purses.iter() {
        purse.empty_it()?;
    }
    harmless()
}
trait Step {
    fn act_now(&self) -> Result<Value>;
}
struct Start;
struct Finish;
impl Step for Start {
    fn act_now(&self) -> Result<Value> {
        harmless()
    }
}
impl Step for Finish {
    fn act_now(&self) -> Result<Value> {
        take()
    }
}
fn state_step() -> Result<Value> {
    let mut step: Option<Box<dyn Step>> = Some(Box::new(Start));
    let mut round = 0;
    while let Some(now) = step.take() {
        now.act_now()?;
        round += 1;
        step = if round < 2 { Some(Box::new(Finish)) } else { None };
    }
    harmless()
}
struct Wrapper<T> {
    inner: Vec<T>,
}
impl<T: Closes> Wrapper<T> {
    fn each_wrapped(&self) -> Result<Value> {
        for one in self.inner.iter().rev() {
            one.close_it()?;
        }
        harmless()
    }
}

mod agenda {
    pub struct Later;
    impl Later {
        pub fn new(id: i64) -> super::Result<super::Value> {
            super::take()
        }
    }
}
trait Seal {
    fn seal_it(&self) -> Result<Value>;
    fn stamp_it(&self, how: i64) -> Result<Value>;
}
struct Letter;
impl Letter {
    fn seal_it(&self) -> Result<Value> {
        harmless()
    }
}
impl Seal for Letter {
    fn seal_it(&self) -> Result<Value> {
        take()
    }
    fn stamp_it(&self, how: i64) -> Result<Value> {
        take()
    }
}
trait Stamp {
    fn stamp_it(&self) -> Result<Value>;
}
impl Stamp for Letter {
    fn stamp_it(&self) -> Result<Value> {
        harmless()
    }
}
trait FirstExt {
    fn first(&self) -> Result<Value>;
}
impl FirstExt for Vec<i64> {
    fn first(&self) -> Result<Value> {
        take()
    }
}
fn ext_first(numbers: Vec<i64>) -> Result<Value> {
    let found = numbers.iter().as_slice().first();
    harmless()
}
fn shadow_let() -> Result<Value> {
    let step = Finish;
    {
        let step = Start;
        step.act_now()?;
    }
    step.act_now()
}
struct Cover {
    letter: Letter2,
}
struct Letter2;
impl Letter2 {
    fn open_it(&self) -> Result<Value> {
        take()
    }
}
impl Cover {
    fn open_it(&self) -> Result<Value> {
        harmless()
    }
}
impl std::ops::Deref for Cover {
    type Target = Letter2;
    fn deref(&self) -> &Letter2 {
        &self.letter
    }
}
fn deref_star() -> Result<Value> {
    let cover = Cover { letter: Letter2 };
    (*cover).open_it()
}
fn while_shadow() -> Result<Value> {
    let step = Start;
    let steps = vec![1];
    let made = steps.iter().map(|step| Finish).next().unwrap();
    made.act_now()
}
fn closure_shadow() -> Result<Value> {
    let step = Start;
    let finishes: Vec<Finish> = vec![Finish];
    let first = finishes.iter().find(|step| step.act_now().is_ok());
    harmless()
}

#[derive(Clone)]
struct Clerk;
impl Clerk {
    fn write_it(&self) -> Result<Value> {
        take()
    }
    fn send(&self, url: &str) -> Result<Value> {
        take()
    }
    fn push_str(&self, text: &str) -> Result<Value> {
        take()
    }
    fn next_number(&self) -> Result<Value> {
        take()
    }
}
fn own_clone(clerk: &Clerk) -> Result<Value> {
    let clerk = clerk.clone();
    clerk.write_it()
}
struct Runner;
impl Runner {
    fn with_clerk(&self, run: impl Fn(&Clerk) -> Result<Value>) -> Result<Value> {
        run(&Clerk)
    }
}
fn closure_to_own() -> Result<Value> {
    Runner.with_clerk(|clerk| clerk.write_it())
}
enum Level {
    Low,
    High,
}
impl Level {
    fn label_text(&self) -> &'static str {
        match self {
            Level::Low => "low",
            Level::High => "high",
        }
    }
}
fn levels<T>(_: T) -> Vec<Level> {
    vec![Level::Low]
}
fn pure_match(anything: Vec<Box<i64>>) -> Result<Value> {
    let level = [Level::Low, Level::High].into_iter().collect::<Vec<_>>();
    let text = level[0].label_text();
    harmless()
}
impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::Closed => write!(f, "closed"),
            _ => write!(f, "other"),
        }
    }
}
fn error_text() -> Result<Value> {
    let results: Vec<std::result::Result<i64, String>> = vec![];
    let made = results.into_iter().next().unwrap_or(Ok(1));
    let number = "x".parse::<f64>();
    if let Err(error) = number {
        let text = error.to_string();
    }
    let other: Vec<_> = vec![1];
    let text = other[0].to_string();
    harmless()
}
fn foreign_new() -> Result<Value> {
    let (sender, receiver) = std::sync::mpsc::channel();
    sender.send("x").unwrap();
    harmless()
}
fn from_text(text: &str) -> Result<Value> {
    let step = std::hint::black_box::<Clerk>(Clerk);
    step.write_it()
}
fn from_block() -> Result<Value> {
    let clerk = {
        let name = "x";
        Clerk
    };
    clerk.write_it()
}
fn with_capacity() -> Result<Value> {
    let mut text = String::with_capacity(8);
    text.push_str("x");
    harmless()
}
fn collect_infer(numbers: Vec<i64>) -> Result<Value> {
    let clerks: Vec<_> = numbers.iter().map(|_| Clerk).collect();
    for clerk in &clerks {
        clerk.write_it()?;
    }
    harmless()
}
fn string_new() -> Result<Value> {
    let mut text = String::new();
    text.push_str("x");
    harmless()
}
