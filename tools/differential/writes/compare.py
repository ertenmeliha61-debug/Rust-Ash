#!/usr/bin/env python3
"""Compares the results of the original with those of the port, and groups the differences:

    compare.py scenarios.jsonl original.jsonl port.jsonl [--max N] [--write FILE [--size KB]]

Only the first different operation of a scenario is reported, since the later ones depend on it. What is
different on purpose is counted by its name. `--write` puts scenarios on which both agree, with the
original's results, into a file for the tests. They are chosen so that they cover much in little space.
"""

import argparse
import collections
import json
import re


def load(path):
    with open(path) as file:
        return [json.loads(line) for line in file]


def contains(value, text):
    return text in json.dumps(value)


def without(value, name):
    if isinstance(value, dict):
        return {key: without(item, name) for key, item in value.items() if key != name}
    if isinstance(value, list):
        return [without(item, name) for item in value]
    return value


def unwrapped(value):
    """Without the class around a single error."""
    if isinstance(value, dict):
        if set(value) == {"class", "errors"} and len(value["errors"]) == 1:
            return unwrapped(value["errors"][0])
        return {key: unwrapped(item) for key, item in value.items()}
    if isinstance(value, list):
        return [unwrapped(item) for item in value]
    return value


def leaves(value):
    if isinstance(value, dict):
        return sorted(leaf for item in value.values() for leaf in leaves(item))
    if isinstance(value, list):
        return sorted(leaf for item in value for leaf in leaves(item))
    return [json.dumps(value)]


def additional(shorter, longer):
    """The kinds of the log entries that the longer log has in addition, if that is the only
    difference."""
    position, kinds = 0, set()
    for entry in longer:
        if position < len(shorter) and shorter[position] == entry:
            position += 1
        else:
            kinds.add(entry[0])
    return kinds if position == len(shorter) else {None}


def failed_batches(result):
    return result.get("error_count", 0) > 0


def more_notified(left, right):
    """Whether the only difference is that the left side has more notifications."""
    def rest(side):
        return [entry for entry in side.get("log") or [] if entry[0] != "notified"]

    def sent(side):
        returned = (side.get("result") or {}).get("notifications") or []
        return len(returned) + len(side.get("log") or [])

    return rest(left) == rest(right) and sent(left) > sent(right)


def checks_invalid(log):
    """Whether a validation with `only_when_valid?` saw an invalid changeset."""
    return any(entry[:2] == ["validate", "valid"] and str(entry[2]).endswith("!") for entry in log)


def without_expressions(value, other):
    """Without the changes that are an expression on one of both sides, or not cast yet."""
    if isinstance(value, dict) and set(value) == {"$ci"}:
        return value["$ci"]
    if isinstance(value, dict) and isinstance(other, dict):
        if set(value) == {"$map"} == set(other):
            known, others = ({json.dumps(key): item for key, item in side["$map"]} for side in (value, other))
            return [[key, without_expressions(item, others.get(key))] for key, item in known.items()
                    if "$expr" not in (item, others.get(key))]
        return {key: without_expressions(item, other.get(key)) for key, item in value.items()}
    if isinstance(value, list) and isinstance(other, list) and len(value) == len(other):
        return [without_expressions(*items) for items in zip(value, other)]
    return value


def unordered(value):
    """The first error of a batch depends on the order, too."""
    if isinstance(value, dict):
        return {key: unordered(item) for key, item in value.items() if key != "path"}
    if isinstance(value, list):
        return sorted((unordered(item) for item in value), key=json.dumps)
    if isinstance(value, str):
        return re.sub("Failed to validate expression .*", "", value)
    return value


def same_items(left, right):
    return sorted(map(json.dumps, left or [])) == sorted(map(json.dumps, right or []))


# What is still run after the data layer gave up on a transaction
AFTER = {"after_transaction", "around_transaction end", "around_action end", "after_transaction()"}
CRASHES = [
    "(CaseClauseError)",
    "no function clause matching in Access.get/3",
    "key :bulk_destroy_index not found",
    "argument error",
    "(ArithmeticError)",
    "function nil.__struct__/0 is undefined",
    "protocol Enumerable not implemented",
    "Original data is not available for this changeset",
    "Invalid reference",
]


def intended(layer, op, theirs, ours):
    """The name of a difference that is explained in `docs/porting.md`."""
    kind, action, options = op["op"], op.get("action", ""), op.get("options") or {}
    their_log, our_log = theirs.get("log") or [], ours.get("log") or []
    their, our = theirs.get("result"), ours.get("result")
    if not isinstance(their, dict) or not isinstance(our, dict):
        return None
    if kind == "transaction":
        return intended_in_transaction(layer, op, theirs, ours)
    bulk = kind in ("bulk_update", "bulk_destroy", "update_many")
    same_state = theirs.get("state") == ours.get("state")
    if "stream" in their and "stream" in our and same_state and same_items(their_log, our_log):
        returned = [item for item in their["stream"] if item[0] != "ok" or options.get("return_records?")]
        if same_items(returned, our["stream"]):
            return "the order of results" if len(returned) == len(their["stream"]) else "records that nobody asked for"
    if kind == "bulk_update" and "stream" in their and "stream" in our:
        failures = [len([item for item in side["stream"] if item[0] == "error"]) for side in (their, our)]
        if failures[0] > failures[1]:
            return "an error of the data layer only fails its record"
    failed = their.get("status") == "error" == our.get("status")
    if contains(their, '"$state": "built"') and contains(our, '"$state": "built"') and "select" in options:
        return "loading on records that a hook made up"
    if contains(their, "Multiple records matching keys") and without(ours, "path") == without(theirs, "path"):
        return "the path of an error that is only a text"
    if contains(their, '"[%Ash.Error'):
        return "several errors after a rollback"
    if '":missing"' in json.dumps(op) and "manage" in action:
        return "`on_match: :missing`"
    if any(contains(their, crash) for crash in CRASHES):
        return "the original crashes"
    if bulk and checks_invalid(their_log):
        return "`only_when_valid?` of validations"
    if layer == "Mnesia" and action in ("destroy_late", "update_checked") and additional(their_log, our_log) != {None}:
        return "the original crashes"
    if same_state and additional(their_log, our_log) <= AFTER and our_log != their_log:
        return "hooks see errors of the data layer"
    if kind == "bulk_update" and options.get("stop_on_error?") is False and (
        their.get("error_count", 0) > our.get("error_count", 0)
    ):
        return "an error of the data layer only fails its record"
    if layer != "Ets" and any(name in action for name in ("manage", "pages", "relate")):
        plain = [unwrapped(without(without(side, "crumbs"), "path")) for side in (theirs, ours)]
        if plain[0] == plain[1]:
            return "errors of managed relationships know their input in a transaction"
        results = [without(side["result"], "notifications") for side in plain]
        if layer == "Mnesia" and leaves(theirs) == leaves(ours):
            return "the order of related records in Mnesia"
        if layer == "Mnesia" and results[0] == results[1] and same_items(their_log, our_log) and same_items(
            their.get("notifications"), our.get("notifications")
        ):
            return "the order of related records in Mnesia"
        rewrites = contains(op, "order_is_key") and contains(op, "$record") or contains(op, ":unrelate")
        if layer == "Mnesia" and rewrites and their.get("ok") and our.get("ok"):
            return "the original writes whole records in Mnesia"
    if kind == "bulk_create" and layer != "Ets" and failed_batches(their) and same_state:
        plain = [unwrapped(without(without(side, "crumbs"), "path")) for side in (their, our)]
        if without(plain[0], "notifications") == without(plain[1], "notifications") and more_notified(theirs, ours):
            return "notifications of a create that was rolled back"
    if contains(op, '["bulk?", true]') and contains(op, "$record") and '":labels"' in json.dumps(op):
        return "`bulk?` relates records that are given"
    if kind == "bulk_destroy" and contains(op, '"after_transaction"') and more_notified(theirs, ours):
        return "notifications of failed destroys"
    failed = failed or "stream" in our and all(item[0] == "error" for item in our["stream"])
    if kind == "bulk_create" and layer != "Ets" and failed and "state" in theirs and "state" not in ours:
        return "a failed statement leaves nothing"
    if kind == "bulk_destroy" and (options.get("filter") or "limit" in op.get("query", {})):
        shown = {"destroy_late": "too much", "destroy_guarded": "must equal true"}.get(action)
        failed = their.get("error_count") or "stream" in their
        if shown and failed and (contains(their, shown) or not their.get("errors")):
            return "validations of other records"
    if kind == "bulk_destroy" and "notification_metadata" in options:
        if contains(ours, '":extra", 1') and not contains(theirs, '":extra", 1'):
            return "`notification_metadata` of destroys"
    keys = [str(reference[1]) for reference in op.get("records", [])]
    if len(keys) != len(set(keys)) and same_state and their.get("status") == our.get("status"):
        return "the same record twice"
    if options.get("read_action") == ":paged" and "stream_batch_size" in options:
        return "`stream_batch_size`"
    if bulk and "select" in options and json.dumps(ours).count("$not_loaded") > json.dumps(theirs).count("$not_loaded"):
        return "`select` of atomic batches"
    if op.get("resource") == "Flow" or op.get("record", [""])[0] == "Flow":
        their_state, our_state = without_expressions(theirs, ours), without_expressions(ours, theirs)
        if their_state == our_state:
            return "the value of an atomic update is known"
        if unordered(their_state) == unordered(our_state):
            return "the order of results"
        if same_state and failed and all(contains(side, "Returned from bulk query") for side in (their, our)):
            return "the first atomic validation that fails"
    if ":stream" in options.get("strategy", []) and op["resource"] in ("Doc", "Page") and "records" in op:
        changed = [(side.get("state") or {}).get(op["resource"], []) for side in (theirs, ours)]
        fewer = [sum(len(items or []) for items in (change, side.get("records"), side.get("errors")))
                 for change, side in zip(changed, (their, our))]
        if all(change in changed[0] for change in changed[1]) and fewer[1] < fewer[0]:
            return "records of other tenants"
    if kind.startswith("bulk") and same_state and same_items(their_log, our_log) and all(
        same_items(their.get(name), our.get(name)) for name in ("records", "errors", "notifications")
    ):
        return "the order of results"
    return None


def intended_in_transaction(layer, op, theirs, ours):
    """The log belongs to all operations, but the results tell which one is different."""
    results = [side["result"].get("ok") for side in (theirs, ours)]
    if all(isinstance(result, list) for result in results) and len(results[0]) == len(results[1]):
        for inner, their, our in zip(op["ops"], *results):
            both_dicts = isinstance(their, dict) and isinstance(our, dict)
            if both_dicts and without(their, "notifications") == without(our, "notifications") and their != our:
                if contains(inner, '"transaction": ":all"'):
                    return "notifications of a transaction in a transaction"
            if their != our:
                if checks_invalid(theirs.get("log") or []):
                    return "`only_when_valid?` of validations"
                return intended(layer, inner, {"result": their}, {"result": our})
    if more_notified(theirs, ours) and contains(op, '"transaction": ":all"') and contains(op, '"return_notifications?": true'):
        return "notifications of a transaction in a transaction"
    if theirs.get("state") == ours.get("state") and additional(theirs.get("log") or [], ours.get("log") or []) <= AFTER:
        return "hooks see errors of the data layer"
    if any(contains(theirs, crash) for crash in CRASHES):
        return "the original crashes"
    if checks_invalid(theirs.get("log") or []):
        return "`only_when_valid?` of validations"
    if more_notified(theirs, ours) and theirs["result"] == ours["result"]:
        missing = [entry for entry in theirs["log"] if entry not in (ours.get("log") or [])]
        if all("from" in entry[1] for entry in missing):
            return "notifications of hooks in a transaction, without `notify?`"
    return None


def differences(left, right, path=""):
    if isinstance(left, dict) and isinstance(right, dict):
        for key in sorted(set(left) | set(right)):
            if left.get(key) != right.get(key) or (key in left) != (key in right):
                yield from differences(left.get(key, "<none>"), right.get(key, "<none>"), f"{path}.{key}")
    elif isinstance(left, list) and isinstance(right, list) and len(left) == len(right):
        for index, (a, b) in enumerate(zip(left, right)):
            yield from differences(a, b, f"{path}[{index}]")
    elif left != right:
        yield path, left, right


def short(value, length):
    text = value if isinstance(value, str) else json.dumps(value)
    return re.sub(r"\d{4,}", "N", text)[:length].replace("\n", "\\n")


def features(scenario, results):
    """What a scenario is about, to choose different ones."""
    found = set()
    for op, result in zip(scenario["ops"], results):
        kind, action, options = op["op"], op.get("action"), op.get("options") or {}
        outcome = result["result"]
        status = "skipped"
        if isinstance(outcome, dict):
            status = outcome.get("status") or ",".join(sorted(outcome))
        spec = dict(options.get("context", {}).get("spec", {}))
        found |= {(kind, action, status, scenario["layer"]), (kind, status, str(options.get("strategy")))}
        found |= {(kind, name, str(value)[:20], status) for name, value in options.items() if name != "context"}
        for name, _, instructions in spec.pop("manage", []):
            found |= {(name, option, json.dumps(value)) for option, value in instructions["$kw"]}
        found |= {(kind, action, step, point) for step, points in spec.items() for point in points}
        found |= {(kind, action, field) for field in re.findall(r'"kind": "([\w.]+)"', json.dumps(outcome))}
        found |= {(kind, action, "log", entry[0]) for entry in result.get("log", [])}
        if kind == "transaction" and isinstance(outcome, dict):
            inner = [{"result": inner} for inner in outcome.get("ok") or op["ops"]]
            found |= {(kind, status, *feature) for feature in features({**scenario, "ops": op["ops"]}, inner)}
    return found


def choose(agreed, size):
    """Takes the scenario that adds the most for its length, until the file is full."""
    lines, seen = [], set()
    candidates = []
    for scenario, results in agreed:
        line = json.dumps({**scenario, "results": results}, separators=(",", ":"), ensure_ascii=False)
        candidates.append((features(scenario, results), line))
    while candidates and size > 0:
        best = max(candidates, key=lambda candidate: len(candidate[0] - seen) / len(candidate[1]))
        if not best[0] - seen:
            break
        candidates.remove(best)
        if len(best[1]) <= size:
            lines.append(best[1])
            seen |= best[0]
            size -= len(best[1]) + 1
    return lines


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("files", nargs=3)
    parser.add_argument("--max", type=int, default=25)
    parser.add_argument("--length", type=int, default=300)
    parser.add_argument("--write")
    parser.add_argument("--size", type=int, default=100)
    options = parser.parse_args()

    groups, reasons, agreed, operations, states = {}, collections.Counter(), [], 0, 0
    for index_of_all, (scenario, original, port) in enumerate(zip(*map(load, options.files))):
        agrees = True
        for index, (op, theirs, ours) in enumerate(zip(scenario["ops"], original["results"], port["results"])):
            operations += 1
            if theirs == ours:
                continue
            agrees = False
            if json.dumps(ours).count('"$state": "deleted"') > json.dumps(theirs).count('"$state": "deleted"'):
                theirs, ours = without(theirs, "$state"), without(ours, "$state")
                if theirs == ours:
                    states += 1
                    continue
            if reason := intended(scenario["layer"], op, theirs, ours):
                reasons[reason] += 1
                break
            found = list(differences(theirs, ours))
            found.sort(key=lambda difference: not difference[0].startswith(".result"))
            path, left, right = found[0]
            key = (re.sub(r"\[\d+\]", "[]", path), short(left, 60), short(right, 60))
            groups.setdefault(key, []).append((scenario, index, op, found))
            break
        if agrees:
            agreed.append((scenario, original["results"]))

    count = sum(map(len, groups.values()))
    print(f"{index_of_all + 1} scenarios, {operations} operations, "
          f"{count} scenarios differ in {len(groups)} ways")
    if states:
        print(f"  {states} x intended: the state of destroyed records")
    for reason, times in reasons.most_common():
        print(f"  {times} x intended: {reason}")
    for key, examples in sorted(groups.items(), key=lambda group: -len(group[1]))[: options.max]:
        scenario, index, op, found = examples[0]
        print(f"\n== {len(examples)} x {' | '.join(key)}")
        print(f"   {scenario['id']} {scenario['layer']} operation {index}: {json.dumps(op)[:options.length * 3]}")
        for path, left, right in found[:3]:
            print(f"      {path}\n         original {short(left, options.length)}\n         port     {short(right, options.length)}")

    if options.write:
        with open(options.write, "w") as file:
            file.writelines(line + "\n" for line in choose(agreed, options.size * 1000))


if __name__ == "__main__":
    main()
