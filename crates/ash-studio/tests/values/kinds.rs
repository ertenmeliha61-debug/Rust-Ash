//! Types that macros and aliases make, and services with states.

use ash::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};

domain! { pub Kinds; resources { resource KindsCase } }
resource! {
    pub KindsCase, domain: Kinds, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions {
        action :a50_macro_type, :integer { run |_, _| macro_type(&UserId(1)) }
        action :a51_macro_type_static, :integer { run |_, _| macro_type_static() }
        action :a52_local_alias, :integer { run |_, _| local_alias() }
        action :a53_same_line, :integer { run |_, _| first_line() }
        action :a54_chunk_save, :integer { run |_, _| { drop((Depot { store: Arc::new(PgStore) }).sweep(vec![Parcel])); Ok(1) } }
        action :a55_current, :integer { run |_, _| { (Desk { current: Arc::new(Mutex::new(None)) }).finish_current()?; Ok(1) } }
        action :a56_values_max, :integer { run |_, _| busiest(&BTreeMap::new()) }
        action :a57_match_ref_shadow, :integer { run |_, _| match_ref(Pair { step: Start2 }) }
        action :a58_typestate, :integer { run |_, _| typestate(Draft) }
        action :a59_or_pattern, :integer { run |_, _| boxed_fn_field() }
        action :a60_static_list, :integer { run |_, _| static_list() }
        action :a61_const_alias_mod, :integer { run |_, _| Ok(1) }
        action :a62_generic_deref, :integer { run |_, _| generic_deref(Locked { inner: Purse }) }
        action :a63_arc_mutex_clone, :integer { run |_, _| arc_mutex(Arc::new(Mutex::new(Purse))) }
        action :a64_option_ref_param, :integer { run |_, _| option_ref(Some(&Purse)) }
        action :a65_result_and, :integer { run |_, _| last_of(vec![Purse]) }
        action :a66_retry_builder, :integer { run |_, _| { drop(via_spawn(Arc::new(Purse))); Ok(1) } }
        action :a67_own_index, :integer { run |_, _| vec_index_nested(vec![vec![Purse]]) }
        action :a68_from_fn_type, :integer { run |_, _| std::iter::once(Purse).map(|p| p.empty_it()).next().unwrap() }
        action :a69_as_slice, :integer { run |_, _| keys(&HashMap::new()) }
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

macro_rules! ids { ($($name:ident),*) => { $(pub struct $name(i64);)* }; }
ids!(OrderId, UserId);
impl UserId {
    fn load_user(&self) -> Result<Value> {
        take()
    }
    fn forget_all() -> Result<Value> {
        take()
    }
}
fn macro_type(id: &UserId) -> Result<Value> {
    id.load_user()
}
fn macro_type_static() -> Result<Value> {
    UserId::forget_all()
}
impl Purse {
    fn empty_static() -> Result<Value> {
        take()
    }
}
fn local_alias() -> Result<Value> {
    type Fast = Purse;
    Fast::empty_static()
}
#[rustfmt::skip]
fn first_line() -> Result<Value> { second_line() }
fn second_line() -> Result<Value> {
    take()
}
struct Depot {
    store: Arc<dyn Finds>,
}
impl Depot {
    async fn sweep(&self, parcels: Vec<Parcel>) -> std::result::Result<i64, Problem> {
        for batch in parcels.chunks(10) {
            for parcel in batch {
                parcel.send_off()?;
            }
        }
        Ok(1)
    }
}
struct Desk {
    current: Arc<Mutex<Option<Purse>>>,
}
impl Desk {
    fn finish_current(&self) -> Result<Value> {
        let guard = self.current.lock().unwrap();
        if let Some(purse) = guard.as_ref() {
            purse.empty_it()?;
        }
        if let Some(purse) = &*guard {
            purse.empty_it()?;
        }
        harmless()
    }
}
fn busiest(purses: &BTreeMap<i64, Purse>) -> Result<Value> {
    match purses.first_key_value() {
        Some((id, purse)) => purse.empty_it(),
        None => harmless(),
    }
}
struct Start2;
struct Pair {
    step: Start2,
}
struct Pair2 {
    step: Finish2,
}
struct Finish2;
impl Start2 {
    fn act_two(&self) -> Result<Value> {
        harmless()
    }
}
impl Finish2 {
    fn act_two(&self) -> Result<Value> {
        take()
    }
}
fn match_ref(pair: Pair) -> Result<Value> {
    let other = Some(Pair2 { step: Finish2 });
    let step = match &other {
        Some(pair) => &pair.step,
        None => return harmless(),
    };
    step.act_two()
}
struct Draft;
struct Sent;
impl Draft {
    fn send_draft(self) -> std::result::Result<Sent, Problem> {
        Ok(Sent)
    }
    fn next_state(&self) -> Start2 {
        Start2
    }
}
impl Sent {
    fn next_state(&self) -> Finish2 {
        Finish2
    }
}
fn typestate(letter: Draft) -> Result<Value> {
    let state = match letter.send_draft() {
        Ok(letter) => letter.next_state(),
        Err(error) => return Err(error.into()),
    };
    state.act_two()
}
struct Hooks {
    after: Option<Box<dyn Fn() -> Result<Value>>>,
}
fn boxed_fn_field() -> Result<Value> {
    let hooks = Hooks { after: Some(Box::new(take)) };
    if let Some(after) = &hooks.after {
        after()?;
    }
    harmless()
}
static TILLS: [Purse; 2] = [Purse, Purse];
fn static_list() -> Result<Value> {
    for till in &TILLS {
        till.empty_it()?;
    }
    harmless()
}
struct Locked<T> {
    inner: T,
}
impl<T> std::ops::Deref for Locked<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.inner
    }
}
fn generic_deref(locked: Locked<Purse>) -> Result<Value> {
    locked.empty_it()
}
fn arc_mutex(purse: Arc<Mutex<Purse>>) -> Result<Value> {
    let copy = purse.clone();
    let guard = copy.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.empty_it()
}
fn option_ref(purse: Option<&Purse>) -> Result<Value> {
    purse.map_or_else(harmless, |purse| purse.empty_it())
}
fn last_of(purses: Vec<Purse>) -> Result<Value> {
    let Some(purse) = purses.into_iter().reduce(|first, _| first) else { return harmless() };
    purse.empty_it()
}
async fn via_spawn(purse: Arc<Purse>) -> Result<Value> {
    let handle = tokio::spawn({
        let purse = Arc::clone(&purse);
        async move { purse.empty_it().map(|_| ()) }
    });
    let _ = handle.await;
    harmless()
}
fn vec_index_nested(purses: Vec<Vec<Purse>>) -> Result<Value> {
    purses.concat_all();
    purses[0][0].empty_it()
}
trait ConcatAll {
    fn concat_all(&self) {}
}
impl<T> ConcatAll for Vec<T> {}
fn keys(purses: &HashMap<i64, Purse>) -> Result<Value> {
    let mut all: Vec<(&i64, &Purse)> = purses.iter().collect();
    all.sort_by_key(|(id, _)| **id);
    for (id, purse) in all {
        purse.empty_it()?;
    }
    harmless()
}
