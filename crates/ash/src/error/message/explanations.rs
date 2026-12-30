//! The longer messages, which explain what to do about the error.

use super::{Fields, full_message, message};
use crate::data_layer::Feature;
use crate::error::{AshError, jaro_distance};
use crate::resource::{Action, ActionType};
use crate::{Atom, Query, Value};

pub(super) fn invalid_dsl(fields: &Fields) -> String {
    let error = fields.0;
    let module = fields.get("module").map(|module| format!("[{module}]\n")).unwrap_or_default();
    if !error.errors().is_empty() {
        let problems: Vec<String> =
            error.errors().iter().map(|e| format!("* {}", message(e))).collect();
        return format!("{module}{} problems:\n\n{}", problems.len(), problems.join("\n\n"));
    }
    let path: Vec<String> = (fields.get("path").and_then(Value::as_list).unwrap_or_default())
        .iter()
        .map(Value::to_string)
        .collect();
    let path = if path.is_empty() { String::new() } else { format!("{}:\n  ", path.join(" -> ")) };
    format!("{module}{path}{}", fields.text("message"))
}

pub(super) fn no_such_input(fields: &Fields) -> String {
    let input = fields.text("input");
    let inputs: Vec<Atom> = match fields.get("inputs").and_then(Value::as_list) {
        Some(inputs) => inputs.iter().filter_map(Value::as_atom).collect(),
        None => match fields.get("calculation") {
            None => fields.action().map(public_inputs).unwrap_or_default(),
            Some(_) => vec![],
        },
    };
    // A caller who sends an unknown input is told the valid ones, but not the names of private
    // arguments.
    let private = fields.action().map(private_arguments).unwrap_or_default();
    let inputs: Vec<Atom> = inputs.into_iter().filter(|name| !private.contains(name)).collect();
    let similar = match fields.get("did_you_mean").and_then(Value::as_list) {
        Some(names) => names.iter().filter_map(Value::as_atom).collect(),
        None => similar_names(&input, &inputs),
    };
    let valid = valid_inputs(&inputs, &similar);

    if let Some(calculation) = fields.get("calculation") {
        let calculation = match calculation {
            Value::Atom(name) => name.to_string(),
            other => format!("{other:?}"),
        };
        return format!("No such input `{input}` for calculation {calculation}\n\n{valid}");
    }
    let action = format!("{}.{}", fields.inspect("resource"), fields.text("action"));
    let hint = input_hint(fields, &input, &action);
    format!("No such input `{input}` for action {action}\n\n{hint}\n{valid}")
}

/// The arguments that are not accepted from input.
fn private_arguments(action: &Action) -> Vec<Atom> {
    (action.arguments.iter())
        .filter(|argument| !argument.public && !action.accepted().contains(&argument.name))
        .map(|argument| argument.name)
        .collect()
}
fn public_inputs(action: &Action) -> Vec<Atom> {
    let arguments = action.arguments.iter().filter(|a| a.public).map(|a| a.name);
    arguments.chain(action.accepted().iter().copied()).collect()
}

fn valid_inputs(inputs: &[Atom], similar: &[Atom]) -> String {
    if inputs.is_empty() {
        return "No valid inputs exist".into();
    }
    let bullets = |names: &[Atom]| -> String {
        names.iter().map(|name| format!("* {name}")).collect::<Vec<_>>().join("\n")
    };
    let did_you_mean = if similar.is_empty() {
        String::new()
    } else {
        format!("\nDid you mean:\n\n{}\n\n", bullets(similar))
    };
    format!("{did_you_mean}\nValid Inputs:\n\n{}\n", bullets(inputs))
}

/// The names that look like `input`, the least similar one first.
fn similar_names(input: &str, names: &[Atom]) -> Vec<Atom> {
    let mut similar: Vec<(Atom, f64)> = (names.iter())
        .map(|name| (*name, jaro_distance(name, input)))
        .filter(|(_, score)| *score >= 0.8)
        .collect();
    similar.sort_by(|(_, a), (_, b)| a.total_cmp(b));
    similar.into_iter().map(|(name, _)| name).collect()
}

fn input_hint(fields: &Fields, input: &str, action_name: &str) -> String {
    let (Some(resource), Some(action)) = (fields.resource(), fields.action()) else {
        return String::new();
    };
    if matches!(action.type_, ActionType::Read | ActionType::Action) {
        return format!(
            "Perhaps you meant to add an argument called `{input}` to {action_name}?\n"
        );
    }
    let Some(attribute) = Atom::existing(input).and_then(|name| resource.attribute(name)) else {
        return format!("No such attribute on {resource:?}, or argument on {action_name}");
    };
    let exists =
        format!("The attribute exists on {resource:?}, but is not accepted by {action_name}\n\n");
    if !attribute.writable {
        format!(
            "{exists}The attribute is currently `writable?: false`, which means that it can never \
             be accepted by an action.\n"
        )
    } else if !attribute.public {
        format!(
            "{exists}The attribute is currently `public?: false`, which means that it is not \
             accepted when using `:*`, i.e in `accept :*`.\n\n\
             Perhaps you meant to make the attribute public, or add it to the accept list for \
             {action_name}?\n"
        )
    } else {
        format!("{exists}Perhaps you meant to add it to the accept list for {action_name}?\n")
    }
}

pub(super) fn non_streamable_action(fields: &Fields) -> String {
    let resource = fields.inspect("resource");
    let action = fields.text("action");
    let types = match fields.get("types") {
        Some(types) => format!("{types:?}"),
        None => "[:keyset]".into(),
    };
    let how_to_enable = format!(
        "There are two ways to handle this.\n\n\
         1.) Use the `allow_stream_with` or `stream_with` options to control what strategies are \
         allowed.\n\
         2.) Enable the respective required pagination type on the action {action}, for \
         example:\n\n    \
         # allow keyset\n    pagination keyset?: true, required?: false\n\n    \
         # allow offset\n    pagination offset?: true, required?: false\n\n    \
         # allow both\n    pagination offset?: true, keyset?: true, required?: false"
    );
    let pairing = [("for_bulk_update", "update"), ("for_bulk_destroy", "destroy")]
        .into_iter()
        .find_map(|(field, kind)| Some((fields.get(field)?, kind)));
    match pairing {
        Some((bulk_action, kind)) => format!(
            "You are attempting to pair read action {action} with bulk {kind}\n\
             action {bulk_action}, but {resource}.{action} does not\n\
             support streaming with one of {types}.\n\n{how_to_enable}"
        ),
        None => format!(
            "Action {resource}.{action} does not support streaming with one of {types}.\n\n\
             {how_to_enable}"
        ),
    }
}

pub(super) fn invalid_load_query(error: &AshError) -> String {
    let load_path = error.get("load_path").and_then(Value::as_list).unwrap_or_default();
    let query = match error.get("query") {
        Some(Value::Opaque(query)) => query.downcast_ref::<Query>(),
        _ => None,
    };
    let mut errors: Vec<&AshError> = query.map_or(vec![], |query| query.errors.iter().collect());
    errors.sort_by_cached_key(|error| {
        let path = error.path();
        (path.len(), path.iter().map(|part| format!("{part:?}")).collect::<Vec<_>>())
    });
    let lines: Vec<String> = (errors.into_iter())
        .map(|error| {
            let path = Value::list(load_path.iter().chain(error.path()).cloned());
            format!("* {path:?} - {}", full_message(error))
        })
        .collect();
    format!("Invalid query\n{}", lines.join("\n"))
}

pub(super) fn not_temporal_safe(fields: &Fields) -> String {
    let module = fields.inspect("module");
    let action = match fields.get("action") {
        None => format!("an action on {}", fields.inspect("resource")),
        Some(action) => format!("{}.{action}", fields.inspect("resource")),
    };
    let type_ = fields.text("type");
    format!(
        "{module} is not temporal safe, but {action} runs on a temporal resource.\n\n\
         Every action on a temporal resource runs \"as of\" a point in time, which may be in the\n\
         past or in the future. Only {type_}s that declare themselves temporal safe\n\
         may run there: one that never reads the wall clock (use `now()` in expressions, or the\n\
         subject's `as_of`), has no side effects that assume the write is happening now, and\n\
         performs any reads or nested actions through Ash so that `as_of` is threaded to them.\n\n\
         If {module} meets that bar, declare it:\n\n    \
         fn temporal_safe(&self) -> bool {{\n        true\n    }}\n\n\
         If it is only safe with certain options, inspect them and return `false` otherwise.\n\n\
         Anonymous function {type_}s (and the `before_action`/`after_action`-style\n\
         builtins that wrap one) are never temporal safe, because their safety cannot be known.\n\
         Move the logic into a {type_} that implements `temporal_safe`."
    )
}

pub(super) fn pending_codegen(fields: &Fields) -> String {
    let count = match fields.get("diff") {
        Some(Value::List(files)) => files.len(),
        Some(Value::Map(files)) => files.len(),
        _ => 0,
    };
    let title = format!("Pending Code Generation Detected for {count} files");
    if !fields.is_true("explain") {
        return title;
    }
    format!(
        "{title}\n\n\
         Don't worry! This just means Ash needs to generate some files based on your recent \
         changes.\n\n\
         Here's what you can do:\n\n\
         🚀 Ready to generate the files? Create temporary development files so you can keep \
         working:\n\n       cargo ash codegen --dev\n\n\
         🔍 Want to see what will be generated?\n\n       cargo ash codegen --dry-run\n\n\
         ✅ Finished with your changes? Create final production-ready files:\n\n       \
         cargo ash codegen <describe_your_changes>\n\n\
         ‼️ Don't forget to run `cargo ash codegen` without the `--dev` flag before you\n   \
         wrap up!\n\n   \
         Add the following to your CI pipeline to ensure you've always generated up\n   \
         to date files, and that no --dev files are left behind.\n\n       \
         cargo ash codegen --check"
    )
}

pub(super) fn cannot_filter_creates(fields: &Fields) -> String {
    let location = match (fields.get("resource"), fields.get("action")) {
        (None, None) => String::new(),
        (_, None) => format!("\n\nResource: {}", fields.inspect("resource")),
        (_, Some(action)) => {
            format!("\n\nResource: {}, action: {action:?}", fields.inspect("resource"))
        }
    };
    let filter =
        fields.get("filter").map(|filter| format!("\n\nFilter: {filter:?}")).unwrap_or_default();
    let note = if fields.text("reason") == "non_transactional_hooks" {
        "\nThe action has `before_transaction` and/or `around_transaction` hooks. Those run\n\
         *outside* the data-layer transaction, so any side effects they perform cannot be\n\
         rolled back when the post-insert filter check rejects the row. Ash refuses to\n\
         install post-action authorization in this configuration by default.\n\n\
         To opt in, set `allow_post_action_authorization? true` on the create action,\n\
         acknowledging that the non-transactional hooks may fire for create requests that\n\
         ultimately get rejected:\n\n    \
         actions do\n      create :create do\n        allow_post_action_authorization? true\n      \
         end\n    end\n\n\
         Alternatively, remove the `before_transaction` / `around_transaction` hooks, or\n\
         rewrite the policy so it does not need a filter on this create action.\n\n"
            .to_string()
    } else if let Some(resource) = fields.resource() {
        let data_layer = resource.data_layer();
        if !data_layer.can(resource, Feature::Transact) {
            format!(
                "\nThe resource's data layer ({}) does not\n\
                 support transactions, so Ash cannot safely roll back the row if the filter \
                 rejects it\npost-insert. Filter-mode policy checks on create actions are only \
                 supported on\ntransactional data layers.\n\n",
                data_layer.name()
            )
        } else if fields.action().is_some_and(|action| !action.is_transactional()) {
            format!(
                "\nThe action `{}` has `transaction? false`, so Ash cannot\n\
                 safely roll back the row if the filter rejects it post-insert. Either remove\n\
                 `transaction? false` from the action or rewrite the policy to avoid \
                 filter-mode\nchecks on this action.\n\n",
                fields.inspect("action")
            )
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    format!(
        "Cannot use a filter to authorize a create.{location}{filter}\n{note}\n\
{CANNOT_FILTER_CREATES}"
    )
}

const CANNOT_FILTER_CREATES: &str = "\
Ash normally defers filter-mode policy checks on create actions to a post-insert
authorization step inside the action's transaction — the inserted record is loaded back
and the filter is evaluated against it, and the transaction is rolled back if the row
does not match. This error means that deferral could not be set up — typically because:

  * A non-policy authorizer returned a filter for a create changeset (only
    `Ash.Policy.Authorizer` is wired into the post-insert path today).
  * A `base_query` carrying a filter was attached to the create changeset.
  * The check was rendered with `filter_with: :error`, which forces synchronous evaluation.
  * The data layer does not support transactions, or the action sets `transaction? false`.

If you want to keep authorization synchronous for create actions, narrow the policy
`condition` so it does not apply to creates, and add a create-specific policy whose
check is evaluable against the changeset itself (e.g. `changing_attributes/1` or an
actor/context-only expression).

  Given a policy like:

      policy expr(special == true) do
        authorize_if expr(allows_special == true)
      end

  You would rewrite it to not include create actions like so:

      policy [expr(special == true), action_type([:read, :update, :destroy])] do
        authorize_if expr(allows_special == true)
      end

  At which point you could add a `create` specific policy:

      policy [changing_attributes(special: [to: true]), action_type(:create)] do
        authorize_if changing_attributes(special: [to: true])
      end
";
