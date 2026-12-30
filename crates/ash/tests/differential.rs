//! Compares this crate with the original. `tools/differential` made the files that are replayed here
//! by running the same requests with Ash for Elixir. See its readme.

#![recursion_limit = "256"]

#[path = "differential/concurrency/mod.rs"]
mod concurrency;
#[path = "differential/definitions/mod.rs"]
mod definitions;
#[path = "differential/exprs/mod.rs"]
mod exprs;
#[path = "differential/helpers/mod.rs"]
mod helpers;
#[path = "differential/policies/mod.rs"]
mod policies;
#[path = "differential/queries/mod.rs"]
mod queries;
#[path = "differential/reactor/mod.rs"]
mod reactor;
#[path = "differential/reading/mod.rs"]
mod reading;
#[path = "differential/stories/mod.rs"]
mod stories;
#[path = "differential/types/mod.rs"]
mod types;
#[path = "differential/writes/mod.rs"]
mod writes;

use std::sync::Once;

/// The configuration of the project that the original runs in, `config/config.exs` of Ash.
fn configure() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        ash::config::update(|config| {
            config.default_page_type = ash::page::PageType::Keyset;
            config.show_keysets_for_all_actions = false;
            config.no_filter_static_forbidden_reads = false;
            config.keep_read_action_loads_when_loading = false;
            config.read_action_after_action_hooks_in_order = true;
            config.bulk_actions_default_to_errors = true;
            config.redact_sensitive_values_in_errors = true;
            config.validate_domain_resource_inclusion = false;
            config.validate_domain_config_inclusion = false;
            config.show_policy_breakdowns = true;
            config.match_v4_uuids_in_uuid_v7 = true;
            config.log_level = ash::config::LogLevel::Error;
            config.ignore_undecided_manual_checks = true;
            config.trust_unsigned_keysets = true;
            config.show_hidden_dependencies = true;
        });
    });
}
