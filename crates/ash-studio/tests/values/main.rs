//! What a value is decides which method is called. Every case here takes money from a wallet, says why it can not be followed, or
//! has something that looks like it and takes none.
#![allow(dead_code, unused, clippy::all)]

mod containers;
mod kinds;
mod places;

use ash::prelude::*;
use ash_api::Api;
use ash_studio::Studio;
use serde_json::Value as Json;
use std::sync::LazyLock;

pub fn execute(_: &str) -> Result<Value> {
    Ok(1.into())
}
pub fn take() -> Result<Value> {
    execute("UPDATE wallets SET energy = 0")
}
pub fn other_take() -> Result<Value> {
    execute("DELETE FROM vouchers")
}
pub fn harmless() -> Result<Value> {
    Ok(1.into())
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
    let domains = [containers::Values::domain(), kinds::Kinds::domain(), places::Places::domain()];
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
    let is_shown = |lines: &[String], unseen| {
        let has_other = lines.iter().any(|line| line.starts_with("Delete from vouchers"));
        unseen == 0 && (takes_money(lines) || has_other)
    };
    assert_all(
        &[
            "a01_chunks",
            "a02_flatten",
            "a03_zip",
            "a04_filter_ok",
            "a05_unwrap_err",
            "a06_rc_borrow",
            "a07_guard_some",
            "a08_guard_unwrap",
            "a09_guard_match",
            "a10_boxed_future",
            "a11_alias_default",
            "a12_item_of_generic",
            "a16_boxed_closure_param",
            "b01_trait_path_and_inherent",
            "b02_qualified",
            "b03_cfg_alias",
            "b04_cfg_module",
            "b05_cfg_use",
            "b08_shadow_match",
            "b09_shadow_if",
            "b10_private_glob",
            "b12_cfg_field",
            "b13_reassigned",
            "b14_reassigned_loop",
            "b15_type_qself",
            "b16_vec_impl",
            "b17_nested_fn_same_name",
            "b19_field_update",
            "c01_arc_clone",
            "c04_vec_macro",
            "c05_collect_turbofish",
            "c08_let_later",
            "c09_mem_take",
            "c10_const_json",
            "a52_local_alias",
            "a53_same_line",
            "a54_chunk_save",
            "a55_current",
            "a56_values_max",
            "a57_match_ref_shadow",
            "a58_typestate",
            "a60_static_list",
            "a63_arc_mutex_clone",
            "a64_option_ref_param",
            "a65_result_and",
            "a66_retry_builder",
            "a67_own_index",
            "a68_from_fn_type",
            "a69_as_slice",
            "a20_map_next",
            "a21_map_max",
            "a22_map_index",
            "a23_slice_index",
            "a28_boxed_find",
            "a29_arc_option",
            "a30_box_result",
            "a31_vec_opt_iter",
            "a32_max_by",
            "a33_generic_bound_item",
            "a34_entry_modify",
            "a35_iter_flatten_map",
            "a36_select",
            "a37_alias_no_param",
            "a38_alias_new",
            "a39_into_boxed",
            "a40_loop_reassign",
            "a41_field_trait_generic",
            "b20_own_later",
            "b22_trait_path_unique",
            "b24_reassign_in_match",
            "b27_if_let_chain",
            "b28_option_map_loop",
            "b29_closure_input_shadow",
            "c20_own_clone",
            "c21_closure_to_own",
            "c27_async_block",
            "c29_iter_collect_infer",
        ],
        "shown without a mark",
        is_shown,
    );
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
    assert_all(
        &[
            "a15_raw_name",
            "b18_inner_struct_same_name",
            "c07_break_value",
            "a50_macro_type",
            "a51_macro_type_static",
            "a59_or_pattern",
            "a62_generic_deref",
            "b23_ext_on_vec",
            "b25_deref_star",
            "c25_serde",
        ],
        "marked",
        |_, unseen| unseen > 0,
    );
}
#[test]
fn what_takes_no_money_does_not_look_like_it() {
    let is_right = |lines: &[String], unseen| unseen == 0 && !takes_money(lines);
    assert_all(
        &[
            "b06_blanket_channel",
            "b07_blanket_arc",
            "b11_leading_colon",
            "c02_new_map",
            "c03_new_vec",
            "c06_array_try_from",
            "c11_command",
            "b26_two_traits",
            "c22_pure_match",
            "c23_error_text",
            "c24_foreign_new",
            "c28_with_capacity",
            "c30_default_annot",
        ],
        "without a mark and without the statement",
        is_right,
    );
}
#[test]
fn a_refusal_is_shown_however_it_is_written() {
    let is_refused = |lines: &[String], unseen| {
        unseen == 0 && lines.iter().any(|line| line.starts_with("Stop with an error"))
    };
    assert_all(
        &[
            "a13_error_path",
            "a14_ok_or_path",
            "a24_err_into",
            "a25_ok_or_else_path",
            "a26_map_err_refusal",
            "a27_assert",
        ],
        "refused",
        is_refused,
    );
}
