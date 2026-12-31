//! Ways in which people and AI models write the same thing, which all take money from a wallet. Somebody who did not know how the
//! studio works has collected them, because each was left out once without a word, or said something wrong.
#![allow(dead_code, unused, clippy::all)]

mod imports;
mod macros;
mod types;

use ash::prelude::*;
use ash::resource::change::Change;
use ash_api::Api;
use ash_studio::Studio;
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

domain! { pub Shop; resources { resource Wallet } }
resource! {
    pub Wallet, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :state, :string, public?: true }
    actions {
        action :a01_const_in_function, :integer { run |_, _| const_in_function() }
        action :a02_associated_const, :integer { run |_, _| Store.associated_const() }
        action :a03_module_and_function, :integer { run |_, _| settle() }
        action :a04_error_of_function, :integer { run |_, _| error_of_function() }
        action :a05_ok_or_else, :integer { run |_, _| None::<Value>.ok_or_else(|| record_failure("no money")) }
        action :a06_map_err_method, :integer { run |_, _| map_err_method() }
        action :a07_alias_extension, :integer { run |_, _| alias_extension(&Arc::new(1)) }
        action :a08_extension_default, :integer { run |_, _| "x".to_owned().audit() }
        action :a09_extension_slice, :integer { run |_, _| extension_slice(&[Till]) }
        action :a10_macro_impl, :integer { run |_, _| Vault.wipe() }
        action :a11_macro_impl_path, :integer { run |_, _| Vault::wipe_all() }
        action :a12_macro_struct, :integer { run |_, _| macro_struct(&Purse2 { id: 1 }) }
        action :a13_inline_format, :integer { run |_, _| execute(&format!("{UPDATE_ALL} WHERE id = 1")) }
        action :a14_block_comment, :integer { run |_, _| execute("/* charge */ UPDATE wallets SET energy = 0") }
        action :a15_call_procedure, :integer { run |_, _| execute("CALL settle_wallets()") }
        action :a16_include_str, :integer { run |_, _| execute(include_str!("charge.sql")) }
        action :a17_matches_guard, :integer { run |_, _| Ok(i64::from(matches!(take(), Ok(v) if v.as_int().is_some()))) }
        action :a18_macro_refuses, :integer { run |_, _| macro_refuses(3) }
        action :a19_lock_by_name, :integer { run |_, _| ash_limits::with_lock("x", Duration::from_secs(1), take) }
        action :a20_cache_by_name, :integer { run |_, _| ash_cache::fetch("x", 60, take_number).map(Value::from) }
        action :a21_later_input, :integer { run |_, _| later_input() }
        action :a22_fn_cast, :integer { run |_, _| later(take as fn() -> Result<Value>) }
        action :a23_fn_picked, :integer { run |_, _| later(pick(1)) }
        action :a24_fn_of_trait, :integer { run |_, _| { [Till].iter().try_for_each(|_| Ok::<(), AshError>(()))?; [Till].iter().map(Card::pay).collect::<Result<Vec<_>>>()?; Ok(1) } }
        action :a25_fn_const, :integer { run |_, _| later(HANDLER) }
        action :a26_common_match, :integer { run |_, _| common_match(true) }
        action :a27_common_block, :integer { run |_, _| common_block() }
        action :a28_common_entry, :integer { run |_, _| common_entry() }
        action :a29_supertrait_static, :integer { run |_, _| supertrait_static::<Till>() }
        action :a30_associated_type, :integer { run |_, _| associated_type::<Till>() }
        action :a31_display_sql, :integer { run |_, _| execute(&Statement::Charge.to_string()) }
        action :a32_from_into, :integer { run |_, _| { let receipt: Receipt = Till.into(); Ok(receipt.0) } }
        action :a33_iterator_for, :integer { run |_, _| iterator_for() }
        action :a34_local_in_method, :integer { run |_, _| Store.local_in_method() }
        action :a35_local_with_helper, :integer { run |_, _| local_with_helper() }
        action :a36_closure_extension, :integer { run |input, _| input.charge_input() }
        action :a37_own_webhook, :integer { run |_, _| Webhook.send() }
        action :a38_sql_in_words, :integer { run |_, _| execute(&(String::from("UPDATE ") + "wallets" + " SET energy = 0")) }
        action :a39_json_new, :integer { run |_, _| { let _ = json!({ "ticket": Ticket::new() }); Ok(1) } }
        action :a40_thread_local, :integer { run |_, _| Ok(LEDGER.with(|ledger| ledger.0)) }
        action :a41_only_files, :integer { run |_, _| only_files() }
        action :a42_ref_cell_take, :integer { run |_, _| (Holder { till: RefCell::new(Some(Till)) }).finish() }
        action :a43_renamed_trait, :integer { run |_, _| renamed_trait(&Till) }
        action :a44_macro_implements, :integer { run |_, _| macro_implements(&Till) }
        action :a45_yield, :integer { run |_, _| yields() }
        action :a46_glob_polluted, :integer { run |_, _| glob_polluted(&WalletService) }
        action :a47_glob_macro, :integer { run |_, _| globbed::go() }
        action :a48_question_from, :integer { run |_, _| question_from() }
        action :a49_reexport, :integer { run |_, _| drain_all() }
        action :a50_const_fn_inside, :integer { run |_, _| const_fn_inside() }
    }
}

// Stands for a database
pub fn execute(_: &str) -> Result<Value> {
    Ok(1.into())
}
pub fn take() -> Result<Value> {
    execute("UPDATE wallets SET energy = 0")
}
fn take_number() -> Result<i64> {
    take()?;
    Ok(1)
}

fn error_of_function() -> Result<Value> {
    Err(record_failure("no money"))
}
fn control_dyn(card: &dyn Card) -> Result<Value> {
    card.pay()
}
fn control_typed_common() -> Result<Value> {
    let queue: Queue = Queue::fast();
    queue.push(1)
}
fn control_close(till: Option<Till>) -> Result<Value> {
    if let Some(till) = till {
        return till.close();
    }
    Ok(1.into())
}
fn const_in_function() -> Result<Value> {
    const SQL: &str = "UPDATE wallets SET energy = 0";
    execute(SQL)
}
pub struct Store;
impl Store {
    const CHARGE: &'static str = "UPDATE wallets SET energy = 0";
    fn control(&self) -> Result<Value> {
        take()
    }
    fn associated_const(&self) -> Result<Value> {
        execute(Self::CHARGE)
    }
    fn local_in_method(&self) -> Result<Value> {
        struct Step;
        impl Step {
            fn go(&self) -> Result<Value> {
                take()
            }
        }
        Step.go()
    }
}
mod settle {
    pub fn settle() -> super::Result<super::Value> {
        super::take()
    }
}
use settle::settle;

fn record_failure(text: &str) -> AshError {
    let _ = execute("UPDATE wallets SET energy = 0");
    AshError::invalid_argument("points", "is wrong")
}
struct Failure;
impl Failure {
    fn record(self) -> AshError {
        record_failure("x")
    }
}
fn charge_card() -> std::result::Result<(), Failure> {
    Err(Failure)
}
fn map_err_method() -> Result<Value> {
    charge_card().map_err(|failure| failure.record())?;
    Ok(1.into())
}
type Pool = Arc<i64>;
trait WalletStore {
    fn reset(&self) -> Result<Value>;
}
impl WalletStore for Pool {
    fn reset(&self) -> Result<Value> {
        take()
    }
}
fn alias_extension(pool: &Pool) -> Result<Value> {
    pool.reset()
}
trait Audit: fmt::Display {
    fn audit(&self) -> Result<Value> {
        take()
    }
}
impl Audit for String {}
trait ChargeEach {
    fn charge_each(&self) -> Result<Value>;
}
impl ChargeEach for [Till] {
    fn charge_each(&self) -> Result<Value> {
        take()
    }
}
fn extension_slice(tills: &[Till]) -> Result<Value> {
    tills.charge_each()
}

pub struct Till;
struct Vault;
macro_rules! repository {
    ($name:ident) => {
        impl $name {
            fn wipe(&self) -> Result<Value> {
                take()
            }
            fn wipe_all() -> Result<Value> {
                take()
            }
        }
    };
}
repository!(Vault);
macro_rules! model { ($($code:tt)*) => { #[derive(Clone)] $($code)* }; }
model! { pub struct Purse2 { id: i64 } }
impl Purse2 {
    fn empty(&self) -> Result<Value> {
        take()
    }
}
fn macro_struct(purse: &Purse2) -> Result<Value> {
    purse.empty()
}
const UPDATE_ALL: &str = "UPDATE wallets SET energy = 0";
macro_rules! require {
    ($is:expr, $text:expr) => {
        if !$is {
            return Err(AshError::invalid_argument("points", "is wrong"));
        }
    };
}
fn macro_refuses(balance: i64) -> Result<Value> {
    require!(balance > 5, "not enough");
    Ok(1.into())
}
fn later_input() -> Result<Value> {
    ash::later::Later::new(Wallet, "a01_const_in_function")
        .input(ash::map! { id: take_number()? })
        .add()?;
    Ok(1.into())
}
fn later(run: fn() -> Result<Value>) -> Result<Value> {
    run()
}
fn harmless() -> Result<Value> {
    Ok(1.into())
}
fn pick(kind: i64) -> fn() -> Result<Value> {
    match kind {
        1 => take,
        _ => harmless,
    }
}
const HANDLER: fn() -> Result<Value> = take;
trait Card {
    fn pay(&self) -> Result<Value>;
}
impl Card for Till {
    fn pay(&self) -> Result<Value> {
        take()
    }
}
struct Voucher;
impl Card for Voucher {
    fn pay(&self) -> Result<Value> {
        harmless()
    }
}

#[derive(Default)]
struct Queue;
impl Queue {
    fn fast() -> Queue {
        Queue
    }
    fn slow() -> Queue {
        Queue
    }
    fn push(&self, job: i64) -> Result<Value> {
        take()
    }
}
fn common_match(is_fast: bool) -> Result<Value> {
    let queue = match is_fast {
        true => Queue::fast(),
        false => Queue::slow(),
    };
    queue.push(1)
}
fn common_block() -> Result<Value> {
    let queue = {
        let queue = Queue::fast();
        queue
    };
    queue.push(1)
}
fn common_entry() -> Result<Value> {
    let mut queues: HashMap<String, Queue> = HashMap::new();
    queues.entry("x".to_owned()).or_default().push(1)
}
trait Wipe {
    fn wipe_it() -> Result<Value>;
}
trait Repository: Wipe {}
impl Wipe for Till {
    fn wipe_it() -> Result<Value> {
        take()
    }
}
impl Repository for Till {}
fn supertrait_static<R: Repository>() -> Result<Value> {
    R::wipe_it()
}
trait Provider {
    type Gateway: Wipe;
}
impl Provider for Till {
    type Gateway = Till;
}
fn associated_type<P: Provider>() -> Result<Value> {
    P::Gateway::wipe_it()
}
enum Statement {
    Charge,
}
impl fmt::Display for Statement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Statement::Charge => f.write_str("UPDATE wallets SET energy = 0"),
        }
    }
}
struct Receipt(i64);
impl From<Till> for Receipt {
    fn from(_: Till) -> Receipt {
        let _ = take();
        Receipt(1)
    }
}
struct Batches(i64);
impl Iterator for Batches {
    type Item = i64;
    fn next(&mut self) -> Option<i64> {
        take().ok()?;
        None
    }
}
fn iterator_for() -> Result<Value> {
    for _batch in Batches(1) {}
    Ok(1.into())
}
fn local_with_helper() -> Result<Value> {
    struct Step;
    impl Step {
        fn go(&self) -> Result<Value> {
            self.charge()
        }
        fn charge(&self) -> Result<Value> {
            take()
        }
    }
    Step.go()
}
trait InputExt {
    fn charge_input(&self) -> Result<Value>;
}
impl InputExt for ActionInput {
    fn charge_input(&self) -> Result<Value> {
        take()
    }
}
struct Webhook;
impl Webhook {
    fn send(&self) -> Result<Value> {
        take()
    }
}
struct Ticket;
impl Ticket {
    fn new() -> i64 {
        let _ = take();
        1
    }
}
struct Ledger(i64);
fn open_ledger() -> Ledger {
    let _ = take();
    Ledger(1)
}
thread_local! { static LEDGER: Ledger = open_ledger(); }
fn only_files() -> Result<Value> {
    delete_all("wallets.db")?;
    Ok(1.into())
}
fn delete_all(path: &str) -> Result<()> {
    let _ = std::fs::remove_file(path);
    std::fs::remove_dir_all(path).ok();
    Ok(())
}
struct Holder {
    till: RefCell<Option<Till>>,
}
impl Till {
    fn close(self) -> Result<Value> {
        take()
    }
}
impl Holder {
    fn finish(&self) -> Result<Value> {
        if let Some(till) = self.till.take() {
            return till.close();
        }
        Ok(1.into())
    }
}
mod ports {
    pub trait Gateway {
        fn charge(&self) -> super::Result<super::Value>;
    }
}
mod adapters {
    use super::ports::Gateway as GatewayPort;
    use super::*;
    impl GatewayPort for Till {
        fn charge(&self) -> Result<Value> {
            take()
        }
    }
}
impl ports::Gateway for Voucher {
    fn charge(&self) -> Result<Value> {
        harmless()
    }
}
fn renamed_trait(gateway: &dyn ports::Gateway) -> Result<Value> {
    gateway.charge()
}
trait Refund {
    fn refund(&self) -> Result<Value>;
}
impl Refund for Voucher {
    fn refund(&self) -> Result<Value> {
        harmless()
    }
}
macro_rules! refunds { ($($name:ident),*) => { $(impl Refund for $name { fn refund(&self) -> Result<Value> { take() } })* }; }
refunds!(Till);
fn macro_implements(refund: &dyn Refund) -> Result<Value> {
    refund.refund()
}
macro_rules! stream {
    ($($code:tt)*) => {
        harmless()
    };
}
fn yields() -> Result<Value> {
    stream! { for id in [1, 2] { yield take()?; } }
}
mod errors {
    pub struct NoMoney;
}
mod models {
    pub use crate::services::errors::*;
    pub struct Order;
}
mod services {
    pub mod errors {
        pub struct Empty;
    }
    pub struct WalletService;
    impl WalletService {
        pub fn drain(&self) -> super::Result<super::Value> {
            super::take()
        }
    }
}
use models::*;
use services::*;
fn glob_polluted(service: &WalletService) -> Result<Value> {
    service.drain()
}
macro_rules! function {
    ($name:ident) => {
        fn $name() -> Result<Value> {
            crate::take()
        }
    };
}
mod globbed {
    use ash::prelude::*;
    use ash::prelude::{Result, Value};
    use serde_json::*;
    function!(made_here);
    pub fn go() -> Result<Value> {
        made_here()
    }
}
struct AppError(AshError);
impl From<Failure> for AppError {
    fn from(failure: Failure) -> AppError {
        AppError(failure.record())
    }
}
fn question_from() -> Result<Value> {
    fn inner() -> std::result::Result<(), AppError> {
        charge_card()?;
        Ok(())
    }
    inner().map_err(|error| error.0)?;
    Ok(1.into())
}
mod billing {
    pub use crate::billing::wallets::drain_all;
    pub mod wallets {
        pub fn drain_all() -> crate::Result<crate::Value> {
            crate::take()
        }
    }
}
use billing::*;
fn const_fn_inside() -> Result<Value> {
    static CHARGED: LazyLock<Ledger> = LazyLock::new(|| open_ledger());
    Ok(CHARGED.0.into())
}

fn said(text: &Json) -> &str {
    text.as_str().or_else(|| text["text"].as_str()).unwrap()
}
fn lines_of(nodes: &Json, lines: &mut Vec<String>) {
    for node in nodes.as_array().unwrap() {
        let code = node["code"].as_str().unwrap_or_default();
        lines.push(format!("{}: {code}", said(&node["title"])));
        for branch in node["branches"].as_array().unwrap() {
            lines_of(&branch["nodes"], lines);
        }
    }
}
/// What the studio says about each action, and how many places it can not follow.
static ACTIONS: LazyLock<Vec<(String, Vec<String>, u64)>> = LazyLock::new(|| {
    let domains = [
        Shop::domain(),
        types::Office::domain(),
        types::Round::domain(),
        imports::Lab::domain(),
        macros::Yard::domain(),
    ];
    let document = Studio::new(Api::of([]).unwrap()).domains(domains).blueprint();
    let actions = document["actions"].as_array().unwrap().iter().map(|action| {
        let mut lines = vec![];
        for stage in action["stages"].as_array().unwrap() {
            for step in stage["steps"].as_array().unwrap() {
                lines_of(&step["logic"], &mut lines);
            }
        }
        let name = action["name"].as_str().unwrap().to_owned();
        (name, lines, action["unseen"].as_u64().unwrap())
    });
    actions.collect()
});
#[track_caller]
fn assert_all(names: &[&str], what: &str, is_right: impl Fn(&[String], u64) -> bool) {
    let mut wrong = vec![];
    for name in names {
        let (_, lines, unseen) = ACTIONS.iter().find(|(own, ..)| own == name).unwrap();
        if !is_right(lines, *unseen) {
            wrong.push(format!("{name} has {unseen} marks:\n  {}", lines.join("\n  ")));
        }
    }
    assert!(wrong.is_empty(), "{} should be {what}:\n{}", wrong.len(), wrong.join("\n"));
}
fn takes_money(lines: &[String]) -> bool {
    lines.iter().any(|line| line.starts_with("Change wallets"))
}

#[test]
fn the_statement_is_shown() {
    let names = [
        "a01_const_in_function",
        "a02_associated_const",
        "a03_module_and_function",
        "a04_error_of_function",
        "a05_ok_or_else",
        "a06_map_err_method",
        "a07_alias_extension",
        "a08_extension_default",
        "a09_extension_slice",
        "a12_macro_struct",
        "a13_inline_format",
        "a14_block_comment",
        "a16_include_str",
        "a17_matches_guard",
        "a19_lock_by_name",
        "a20_cache_by_name",
        "a21_later_input",
        "a22_fn_cast",
        "a24_fn_of_trait",
        "a26_common_match",
        "a27_common_block",
        "a28_common_entry",
        "a29_supertrait_static",
        "a31_display_sql",
        "a33_iterator_for",
        "a37_own_webhook",
        "a39_json_new",
        "a40_thread_local",
        "a42_ref_cell_take",
        "a43_renamed_trait",
        "a45_yield",
        "a46_glob_polluted",
        "a49_reexport",
        "a50_const_fn_inside",
        "a51_from_str",
        "a52_number_extension",
        "c08_budget",
        "c09_extractor",
        "c10_supertrait",
        "c11_lock_vec",
        "c12_question_mark",
        "g1_prelude_then_glob",
        "g2_only_glob",
        "g3_function_by_glob",
        "g4_glob_then_prelude",
        "g5_plain_reexport",
        "g6_const_block_impl",
        "h1_default_derived",
        "h2_unwrap_own_common",
        "h3_change_closure",
        "h4_change_function",
        "k42_borrow_mut_take",
        "k46_without_glob",
        "n01_nested_super",
        "n02_nested_crate",
        "n03_nested_import",
        "n04_type_path",
        "n05_type_import",
        "n06_type_glob",
        "n07_same_name_crate",
        "n08_other_name_crate",
        "n09_polluted_glob",
        "n10_typed_input",
        "n11_closure_input",
        "n12_pub_in_super_module",
        "n13_super_twice",
    ];
    assert_all(&names, "shown without a mark", |lines, unseen| takes_money(lines) && unseen == 0);
}
/// Whether somebody has asked rust-analyzer about this workspace, so that the studio knows more than the code says.
fn has_index() -> bool {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    ["target/index.scip", "index.scip"].iter().any(|name| workspace.join(name).is_file())
}
#[test]
fn what_is_not_certain_has_a_mark() {
    if has_index() {
        return;
    }
    let names = [
        "a10_macro_impl",
        "a11_macro_impl_path",
        "a18_macro_refuses",
        "a23_fn_picked",
        "a25_fn_const",
        "a30_associated_type",
        "a32_from_into",
        "a34_local_in_method",
        "a35_local_with_helper",
        "a36_closure_extension",
        "a38_sql_in_words",
        "a44_macro_implements",
        "a47_glob_macro",
        "b05_target",
        "g8_macro_in_method",
        "k36_named_function",
    ];
    assert_all(&names, "marked", |_, unseen| unseen > 0);
}
#[test]
fn what_takes_no_money_does_not_look_like_it() {
    // Among them are methods of other types with the names of those that take money, and sentences that begin like SQL.
    let names = [
        "b01_option_take",
        "b02_map_err",
        "b03_fold",
        "b04_send",
        "c01_word_lock",
        "c02_refresh_text",
        "c03_select_text",
        "c04_select_1",
        "c05_delete_text",
        "c06_update_text",
        "c07_json_get",
        "g7_self_target_only",
        "go",
    ];
    let is_right = |lines: &[String], unseen| {
        unseen == 0
            && !takes_money(lines)
            && !lines.iter().any(|line| line.starts_with("Read from the"))
    };
    assert_all(&names, "without a mark and without the statement", is_right);
}
#[test]
fn what_other_crates_and_the_database_do_has_its_line() {
    assert_all(&["a41_only_files"], "shown", |lines, unseen| {
        unseen == 0 && lines.iter().any(|line| line.contains("std::fs::remove_dir_all(path)"))
    });
    for (name, statement) in
        [("a15_call_procedure", "CALL settle_wallets()"), ("g9_copy_from", "COPY wallets")]
    {
        assert_all(&[name], "shown", |lines, _| lines.iter().any(|line| line.contains(statement)));
    }
}
