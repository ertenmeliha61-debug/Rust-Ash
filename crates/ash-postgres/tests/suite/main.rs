//! Tests against a real database. They need its URL in the environment variable
//! `ASH_POSTGRES_URL`, and pass without doing anything when it is not set.

mod actions;
mod aggregates;
mod core;
mod filters;
mod fragments;
mod lateral;
mod migrations;
mod parity;
mod policies;
mod pool;
mod related;
mod sql;
mod support;
mod tables;
mod transactions;
mod values;
