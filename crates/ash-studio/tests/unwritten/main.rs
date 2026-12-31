//! Code that runs although nobody has written a call of it: operators, `From` behind a `?`, `Display` in a text, `Drop`, and what
//! other crates do with a value that they get. All of it takes money from a wallet here, which nobody would expect.
#![allow(dead_code, unused, clippy::all)]

use ash::prelude::*;
use ash_api::Api;
use ash_studio::Studio;
use serde_json::Value as Json;
use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::future::Future;
use std::ops::{Add, AddAssign, Deref, Index, Neg};
use std::pin::Pin;
use std::sync::LazyLock;
use std::task::{Context as Task, Poll};

domain! { pub Shop; resources { resource Wallet } }
resource! {
    pub Wallet, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions {
        action :a01_add, :integer { run |_, _| { let _ = Coin(1) + Coin(2); Ok(1) } }
        action :a02_add_assign, :integer { run |_, _| { let mut coin = Coin(1); coin += Coin(2); Ok(1) } }
        action :a03_equal, :integer { run |_, _| Ok(i64::from(Coin(1) == Coin(2))) }
        action :a04_negative, :integer { run |_, _| { let coin = -Coin(1); Ok(1) } }
        action :a05_index, :integer { run |_, _| Ok(Coin(1)["value"]) }
        action :a06_deref, :integer { run |_, _| Ok(*Lazy(1)) }
        action :a07_behind_deref, :integer { run |_, _| Ok(Lazy(1).abs()) }
        action :a08_equal_in_assert, :integer { run |_, _| { assert_eq!(Coin(1), Coin(2)); Ok(1) } }

        action :b01_question, :integer { run |_, _| { question().map_err(|error| error.0)?; Ok(1) } }
        action :b02_question_of_ash, :integer { run |_, _| { fails()?; Ok(1) } }
        action :b03_question_in_method, :integer { run |_, _| { Coin(1).checked().map_err(|error| error.0)?; Ok(1) } }

        action :c01_format, :integer { run |_, _| execute(&format!("{}", Statement::Charge)) }
        action :c02_format_named, :integer { run |_, _| { let statement = Statement::Charge; execute(&format!("{statement}")) } }
        action :c03_format_assigned, :integer { run |_, _| execute(&format!("{what} and {0}", 1, what = Statement::Charge)) }
        action :c04_debug, :integer { run |_, _| execute(&format!("{:?}", Statement::Charge)) }
        action :c05_print, :integer { run |_, _| { println!("{}", Statement::Charge); Ok(1) } }
        action :c06_panic, :integer { run |_, _| panics() }

        action :d01_drop, :integer { run |_, _| { let _guard = Guard { id: 1 }; Ok(1) } }
        action :d02_drop_of_result, :integer { run |_, _| { let _guard = Guard::open(); Ok(1) } }
        action :d03_drop_of_unit, :integer { run |_, _| { let _seal = Seal; Ok(1) } }
        action :d04_drop_of_tuple, :integer { run |_, _| { keep(Stamp(1)); Ok(1) } }
        action :d05_drop_now, :integer { run |_, _| (Holder { guard: None }).release(Guard::open()) }
        action :d06_drop_of_copy, :integer { run |_, _| copy(&Label { id: 1 }) }

        action :e01_await, :integer { run |_, _| { drop(waits()); Ok(1) } }
        action :e02_serialize, :integer { run |_, _| Ok(serde_json::to_string(&Ledger).map_or(0, |text| text.len() as i64)) }
        action :e03_deserialize, :integer { run |_, _| Ok(serde_json::from_str::<Coupon>("1").map_or(0, |coupon| coupon.0)) }
        action :e04_deserialize_typed, :integer { run |_, _| deserialize_typed("1") }
        action :e05_iterator, :integer { run |_, _| Ok(Batches(1).count() as i64) }
        action :e06_iterator_map, :integer { run |_, _| Ok(Batches(1).map(|batch| batch + 1).max().unwrap_or(0)) }
        action :e07_sorted, :integer { run |_, _| { let mut all = vec![Rank(2), Rank(1)]; all.sort(); Ok(1) } }
        action :e08_in_a_set, :integer { run |_, _| { let mut all = BTreeSet::new(); all.insert(Rank(1)); Ok(1) } }
        action :e09_into_string, :integer { run |_, _| Ok(String::from(Statement::Charge).len() as i64) }
        action :e10_derived_clone, :integer { run |_, _| derived_clone(&Bag { coin: Tag }) }

        // The same with types that only compute something
        action :z01_pure, :integer { run |_, _| pure() }
        action :z02_pure_error, :integer { run |_, _| { pure_error().map_err(|_| AshError::invalid_argument("a", "b"))?; Ok(1) } }
    }
}

fn panics() -> Result<Value> {
    let statement = Statement::Charge;
    panic!("{statement}")
}
fn execute(_: &str) -> Result<Value> {
    Ok(1.into())
}
fn take() {
    let _ = execute("UPDATE wallets SET energy = 0");
}

struct Coin(i64);
impl Add for Coin {
    type Output = Coin;
    fn add(self, other: Coin) -> Coin {
        take();
        Coin(self.0 + other.0)
    }
}
impl AddAssign for Coin {
    fn add_assign(&mut self, other: Coin) {
        take();
        self.0 += other.0;
    }
}
impl PartialEq for Coin {
    fn eq(&self, other: &Coin) -> bool {
        take();
        self.0 == other.0
    }
}
impl fmt::Debug for Coin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl Neg for Coin {
    type Output = Coin;
    fn neg(self) -> Coin {
        take();
        Coin(-self.0)
    }
}
impl Index<&str> for Coin {
    type Output = i64;
    fn index(&self, _: &str) -> &i64 {
        take();
        &self.0
    }
}
struct Lazy(i64);
impl Deref for Lazy {
    type Target = i64;
    fn deref(&self) -> &i64 {
        take();
        &self.0
    }
}

struct Broken;
struct AppError(AshError);
impl From<Broken> for AppError {
    fn from(_: Broken) -> AppError {
        take();
        AppError(AshError::invalid_argument("a", "b"))
    }
}
impl From<Broken> for AshError {
    fn from(_: Broken) -> AshError {
        take();
        AshError::invalid_argument("a", "b")
    }
}
impl From<std::num::ParseIntError> for AppError {
    fn from(_: std::num::ParseIntError) -> AppError {
        AppError(AshError::invalid_argument("a", "is no number"))
    }
}
fn fails() -> std::result::Result<(), Broken> {
    Err(Broken)
}
fn question() -> std::result::Result<i64, AppError> {
    fails()?;
    Ok(1)
}
impl Coin {
    fn checked(&self) -> std::result::Result<i64, AppError> {
        let found = fails().map(|_| 1)?;
        Ok(found)
    }
}

enum Statement {
    Charge,
}
impl fmt::Display for Statement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UPDATE wallets SET energy = 0")
    }
}
impl fmt::Debug for Statement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UPDATE wallets SET energy = 0")
    }
}
impl From<Statement> for String {
    fn from(statement: Statement) -> String {
        "UPDATE wallets SET energy = 0".to_owned()
    }
}

struct Guard {
    id: i64,
}
impl Guard {
    fn open() -> Guard {
        Guard { id: 1 }
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        take();
    }
}
struct Seal;
impl Drop for Seal {
    fn drop(&mut self) {
        take();
    }
}
struct Stamp(i64);
impl Drop for Stamp {
    fn drop(&mut self) {
        take();
    }
}
fn keep(_: Stamp) {}
struct Holder {
    guard: Option<Guard>,
}
impl Holder {
    fn release(&self, guard: Guard) -> Result<Value> {
        drop(guard);
        Ok(1.into())
    }
}
#[derive(Clone)]
struct Label {
    id: i64,
}
impl Drop for Label {
    fn drop(&mut self) {
        take();
    }
}
fn copy(label: &Label) -> Result<Value> {
    let _copy = label.clone();
    Ok(1.into())
}

struct Payment;
impl Future for Payment {
    type Output = i64;
    fn poll(self: Pin<&mut Self>, _: &mut Task<'_>) -> Poll<i64> {
        take();
        Poll::Ready(1)
    }
}
async fn waits() -> i64 {
    Payment.await
}
struct Ledger;
impl serde::Serialize for Ledger {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        take();
        serializer.serialize_i64(1)
    }
}
struct Coupon(i64);
impl<'de> serde::Deserialize<'de> for Coupon {
    fn deserialize<D: serde::Deserializer<'de>>(_: D) -> std::result::Result<Coupon, D::Error> {
        take();
        Ok(Coupon(1))
    }
}
fn deserialize_typed(text: &str) -> Result<Value> {
    let coupon: Coupon = serde_json::from_str(text).map_err(AshError::from_std)?;
    Ok(coupon.0.into())
}
struct Batches(i64);
impl Iterator for Batches {
    type Item = i64;
    fn next(&mut self) -> Option<i64> {
        take();
        None
    }
}
#[derive(PartialEq, Eq)]
struct Rank(i64);
impl PartialOrd for Rank {
    fn partial_cmp(&self, other: &Rank) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Rank {
    fn cmp(&self, other: &Rank) -> std::cmp::Ordering {
        take();
        self.0.cmp(&other.0)
    }
}
struct Tag;
impl Clone for Tag {
    fn clone(&self) -> Tag {
        take();
        Tag
    }
}
#[derive(Clone)]
struct Bag {
    coin: Tag,
}
fn derived_clone(bag: &Bag) -> Result<Value> {
    let _copy = bag.clone();
    Ok(1.into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, Eq, Ord, Hash)]
struct Points(i64);
impl Add for Points {
    type Output = Points;
    fn add(self, other: Points) -> Points {
        Points(self.0 + other.0)
    }
}
impl fmt::Display for Points {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => f.write_str("nothing"),
            points => write!(f, "{points}"),
        }
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        self.number = 0;
    }
}
struct Page {
    number: i64,
}
fn pure() -> Result<Value> {
    let points = Points(1) + Points::default();
    let mut all = HashSet::new();
    all.insert(points);
    let page = Page { number: 1 };
    let text = format!("{points} {points:?} {}", page.number);
    println!("{text}");
    Ok((text.len() as i64 + i64::from(points == Points(1))).into())
}
fn pure_error() -> std::result::Result<i64, AppError> {
    let number: i64 = "1".parse()?;
    Ok(number)
}

fn said(text: &Json) -> &str {
    text.as_str().or_else(|| text["text"].as_str()).unwrap()
}
fn outline(nodes: &Json, depth: usize, lines: &mut Vec<String>) {
    for node in nodes.as_array().unwrap().iter().filter(|node| node["kind"] != "clause") {
        let code = node["code"].as_str().map(|code| format!(": {code}")).unwrap_or_default();
        let note = &node["note"];
        let note = if note.is_null() { String::new() } else { format!(" ({})", said(note)) };
        lines.push(format!("{}{}{code}{note}", "  ".repeat(depth), said(&node["title"])));
        for branch in node["branches"].as_array().unwrap() {
            let has_label = !branch["label"].is_null();
            if has_label {
                lines.push(format!("{}- {}", "  ".repeat(depth + 1), said(&branch["label"])));
            }
            outline(&branch["nodes"], depth + 1 + usize::from(has_label), lines);
        }
    }
}
static ACTIONS: LazyLock<Vec<(String, Vec<String>, u64)>> = LazyLock::new(|| {
    let studio = Studio::new(Api::of([]).unwrap()).domains([Shop::domain()]);
    let document = studio.blueprint();
    let actions = document["actions"].as_array().unwrap().iter().map(|action| {
        let mut lines = vec![];
        for stage in action["stages"].as_array().unwrap() {
            for step in stage["steps"].as_array().unwrap() {
                outline(&step["logic"], 0, &mut lines);
            }
        }
        let name = action["name"].as_str().unwrap().to_owned();
        (name, lines, action["unseen"].as_u64().unwrap())
    });
    actions.collect()
});

fn takes_money(lines: &[String]) -> bool {
    lines.iter().any(|line| line.trim() == "Change wallets")
}
#[track_caller]
fn assert_logic(action: &str, expected: &str) {
    let (_, found, _) = ACTIONS.iter().find(|(name, ..)| name == action).unwrap();
    let expected: Vec<&str> =
        expected.lines().skip(1).map(|line| &line[8.min(line.len())..]).collect();
    let expected: Vec<&str> = expected.into_iter().filter(|line| !line.trim().is_empty()).collect();
    assert_eq!(*found, expected, "\n{}", found.join("\n"));
}

#[test]
fn what_runs_without_a_call_is_shown() {
    for (name, lines, unseen) in ACTIONS.iter().filter(|(name, ..)| !name.starts_with('z')) {
        let logic = lines.join("\n");
        if name == "e04_deserialize_typed" {
            // Only Rust knows that `from_str` makes a coupon.
            assert!(*unseen == 1 && logic.contains("Coupon::deserialize ("), "{name}:\n{logic}");
        } else {
            assert!(takes_money(lines) && *unseen == 0, "{name} has {unseen} marks:\n{logic}");
        }
    }
}
#[test]
fn what_only_computes_something_is_not_mentioned() {
    for (name, lines, unseen) in ACTIONS.iter().filter(|(name, ..)| name.starts_with('z')) {
        let logic = lines.join("\n");
        assert!(!takes_money(lines) && *unseen == 0, "{name} has {unseen} marks:\n{logic}");
        assert!(
            !logic.contains("::fmt") && !logic.contains("no longer needed"),
            "{name}:\n{logic}"
        );
    }
}
#[test]
fn it_says_where_it_happens() {
    assert_logic(
        "b01_question",
        r#"
        Call question: question()
          Call fails: fails()
            Stop with an error: Broken
          Call AppError::from: fails()
            Call take: take()
              Change wallets
            Give back: AppError(AshError::invalid_argument("a", "b"))
        "#,
    );
    // Whoever has the guard then, and at the place where it is certain
    assert_logic(
        "d05_drop_now",
        r#"
        Call open: Guard::open()
          When Guard is no longer needed
            Call take: take()
              Change wallets
        Call release: (Holder { guard: None }).release(Guard::open())
          Call drop: drop(guard)
            Call take: take()
              Change wallets
        "#,
    );
    assert_logic(
        "e02_serialize",
        r#"
        Call serde_json::to_string: serde_json::to_string(&Ledger)
          - given to serde_json::to_string, which decides whether it runs
            Call Ledger::serialize: serde_json::to_string(&Ledger)
              Call take: take()
                Change wallets
              Give back: serializer.serialize_i64(1)
        Give back: serde_json::to_string(&Ledger).map_or(0, |text| text.len() as i64)
        "#,
    );
}
