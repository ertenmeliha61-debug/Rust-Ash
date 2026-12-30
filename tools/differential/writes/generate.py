#!/usr/bin/env python3
"""Makes random scenarios:

    generate.py KIND COUNT SEED > scenarios.jsonl

KIND is one of the functions below that are marked with `@kind`, or `all`.
"""

import json
import pathlib
import random
import re
import sys

KINDS = {}
LAYERS = ["Ets", "Tx", "Mnesia"]


def kind(function):
    KINDS[function.__name__] = function
    return function


class Gen:
    """Random parts of scenarios."""

    def __init__(self, seed):
        self.r = random.Random(seed)
        self.layer = self.pick(*LAYERS)

    def actions(self, names):
        """The original does not apply atomic updates in Mnesia."""
        return [name for name in names if self.layer != "Mnesia" or name not in ATOMIC]

    def pick(self, *options):
        return self.r.choice(options)

    def maybe(self, chance=0.5):
        return self.r.random() < chance

    def weighted(self, **weights):
        return self.r.choices(list(weights), list(weights.values()))[0]

    def some(self, items, least=0, most=None):
        items = list(items)
        count = self.r.randint(least, min(most or len(items), len(items)))
        return self.r.sample(items, count)

    def hooks(self):
        """The error of a batch callback gets lost when it aborts a transaction of Mnesia."""
        return [hook for hook in HOOKS if self.layer != "Mnesia" or hook != "after_batch"]

    # ------------------------------------------------------------------------------- values

    def value(self, name, bad=0.08):
        """A value for an attribute of an item. `bad` is the chance of an invalid one."""
        value = self.pick(*(BAD if self.maybe(bad) else GOOD)[name])
        if name not in ("detail", "details"):
            return value
        # Embedded records with the same key get mixed up when the original loads them.
        text = json.dumps(value)
        while '"KEY"' in text:
            text = text.replace('"KEY"', str(self.r.randint(10**5, 10**6)), 1)
        return json.loads(text)

    def item(self, bad=0.08, least=0, names=None, required=True):
        """Input for an item."""
        names = names or [n for n in GOOD if n not in ("detail", "details", "choice")]
        chosen = self.some(names, least, 6)
        if self.maybe(0.15):
            chosen += self.some(["detail", "details", "choice"], 1, 2)
        if required and self.maybe(0.95) and "name" not in chosen:
            chosen.append("name")
        self.r.shuffle(chosen)
        input = {name: self.value(name, bad) for name in chosen}
        if self.maybe(0.03):
            input["junk"] = 1
        return input

    def keys(self, input):
        """Input can have strings or atoms as keys. Maps with atoms have no defined order, so there can
        only be a single error."""
        if {"detail", "details", "choice"} & set(input):
            return input
        valid = [name in GOOD and json.dumps(value) in map(json.dumps, GOOD[name])
                 for name, value in input.items()]
        if valid.count(False) < 2 and self.maybe(0.2):
            return {"$map": [[":" + key, value] for key, value in input.items()]}
        return input

    def seed(self, items=None, rich=False):
        """What is stored before the first operation."""
        seeds = [["Group", {"id": id, "title": f"g{id}"}] for id in range(1, self.r.randint(2, 4))]
        groups = [seed[1]["id"] for seed in seeds] + [None]
        count = self.r.randint(0, 6) if items is None else items
        for id in range(1, count + 1):
            seeds.append(["Item", {
                "id": id,
                "name": f"item{id}",
                "code": self.pick(None, f"C{id}"),
                "qty": self.r.randint(0, 100),
                "kind": self.pick(":a", ":b", ":c"),
                "active": self.maybe(0.75),
                "group_id": self.pick(*groups),
                **({"tags": self.pick([], ["x"], ["x", "y"])} if self.maybe(0.3) else {}),
                **({"detail": {"$detail": {"$map": [[":key", 100 + id], [":label", "ab"], [":size", 3]]}}}
                   if self.maybe(0.2) else {}),
            }])
        if rich:
            for id in range(1, self.r.randint(1, 7)):
                seeds.append(["Note", {"id": id, "body": f"n{id}", "pos": self.pick(None, id),
                                       "state": self.pick(":open", ":done"),
                                       "item_id": self.pick(None, *range(1, count + 1))}])
            for id in range(1, self.r.randint(1, 5)):
                seeds.append(["Label", {"id": id, "name": f"l{id}", "hidden": self.maybe(0.2)}])
            labels = [seed[1]["id"] for seed in seeds if seed[0] == "Label"]
            for item in range(1, count + 1):
                for label in self.some(labels, 0, 3):
                    seeds.append(["ItemLabel", {"item_id": item, "label_id": label,
                                                "weight": self.r.randint(1, 9)}])
            for item in self.some(range(1, count + 1), 0, 2):
                seeds.append(["Profile", {"id": item, "bio": f"p{item}", "item_id": item}])
        return seeds

    # ------------------------------------------------------------------------------ options

    def spec(self, ids, points):
        """What changes and hooks are told to do."""
        spec = {}
        if self.maybe(0.45):
            fail = {}
            for point in self.some(points, 1, 2):
                fail[point] = "all" if self.maybe(0.2) else self.some(ids, 1, 2) if ids else "all"
            spec["fail"] = fail
        if self.maybe(0.25):
            spec["notify"] = self.some(["before_action", "after_action", "before_batch", "after_batch"], 1, 2)
        if self.maybe(0.3):
            spec["set"] = self.some(
                ["before_action", "after_action", "before_batch", "after_batch", "recover"], 1, 2)
        return spec

    def options(self, ids, points, action="", **chances):
        options = {}
        spec = self.spec(ids, points)
        if action.endswith("traced") and "before_batch" in spec.get("notify", []):
            # The original gives the notification to the next change.
            spec.pop("notify")
        if spec:
            options["context"] = {"spec": spec}
        for name, chance in chances.items():
            if self.maybe(chance):
                options[name + "?"] = self.maybe(0.8)
        if self.maybe(0.05):
            options["select"] = self.some([":name", ":qty", ":kind"], 1)
        if self.maybe(0.05):
            options["load"] = self.some([":note_count", ":shout", ":group", ":notes"], 1, 2)
        if self.maybe(0.05):
            options["notification_metadata"] = {"$map": [[":extra", 1]]}
        return options

    def add_steps(self, op):
        """What is done to a changeset before and after it is built."""
        update = op["op"] != "create"
        op["options"].pop("select", None)
        steps = [["change", ":kind", ":c"], ["force", ":internal", "forced"], ["force", ":qty", 77],
                 ["new", ":qty", 55], ["change", ":qty", 101], ["select", [":name", ":qty"]],
                 ["load", [":shout"]], ["error", "a problem"], ["clear", ":qty"], ["hooks", "own"],
                 ["late_hooks", "own"], ["change", ":code", "zz"]]
        if update:
            steps += [["filter", {"$expr": self.pick("active", "qty<50", "kind==a")}]] * 3
            if self.layer != "Mnesia":
                steps += [["atomic", ":qty", {"$expr": self.pick("qty+1", "qty*2", "7", "nil")}]] * 2
        before = [step for step in self.some(steps, 0, 1) if step[0] in ("change", "force", "filter", "atomic")]
        if op["op"] == "destroy" and before == [["change", ":qty", 101]]:
            before = []
        op["changeset"] = before + ["build"] + self.some(steps, 0, 2)

    def reference(self, ids):
        # The original writes stale records back completely in Mnesia.
        back = 0 if self.layer == "Mnesia" else self.pick(0, 0, 0, 0, 1, 2)
        return ["Item", self.r.choice(ids), back]


GOOD = {
    "id": [7, 8, 9, 10, "11", 12],
    "name": ["ab", "abc", "item1", "item2", "Name", "other", " trimmed ", "x y z"],
    "code": ["A", "a", "b", "C1", "c2", "c3", None],
    "kind": [":a", ":b", "c", "a"],
    "qty": [0, 1, 5, 30, 41, 60, 99, 100, "12", None],
    "price": ["1.5", 2, 0, {"$dec": "3.10"}, 2.25, None],
    "ratio": [1.5, "2.5", 3, 10.5, None],
    "active": [True, True, False, "true", "false"],
    "day": ["2020-01-02", {"$date": "2020-01-03"}, "2020-01-04", None],
    "at": ["2020-01-01T10:00:00Z", {"$at": "2020-01-02T00:00:00Z"}, None],
    "tags": [[], ["a"], ["a", "b", "c"], None],
    "meta": [{"a": 1}, {}, {"$map": [[":b", [1, 2]]]}, None],
    "detail": [{"label": "ab"}, {"label": "abc", "size": 5, "note": "n"}, {"size": 7},
               {"$detail": {"$map": [[":key", "KEY"], [":label", "rec"], [":size", 2]]}}, None],
    "details": [[], [{"label": "a"}, {"label": "b", "key": "KEY"}], [{"key": "KEY", "size": 9}], None],
    "choice": ["text", 5, 100, {"kind": "detail", "label": "x"}, None,
               {"type": "number", "value": 6}],
    "secret": ["abc", "secret", None],
    "group_id": [1, 2, "1", None, 3],
}
BAD = {
    "id": ["x", None, 1.5],
    "name": ["a", "", "much too long a name", None, 5, ["ab"]],
    "code": [5, {"a": 1}],
    "kind": [":z", 3],
    "qty": [-1, 101, "x", 1.5, True],
    "price": [-1, "abc", {"a": 1}],
    "ratio": [11.0, "x", 10.75],
    "active": ["yes", None, 1],
    "day": ["2020-13-01", "x", 5],
    "at": ["x", "2020-01-01"],
    "tags": [["a", "b", "c", "d"], ["toolong"], "a", [None], ["ab", 5, "toolong"]],
    "meta": ["x", 5, [1]],
    "detail": [{}, {"label": "toolong"}, {"label": "a", "size": 60}, {"label": "a", "size": -1},
               {"label": "a", "junk": 1}],
    "details": [[{"size": 1}], [{"label": "a"}, {"label": "toolong"}], [{"label": "a", "size": 60}]],
    "choice": [1.5, {"kind": "detail"}, {"kind": "detail", "label": "toolong"}, [1]],
    "secret": ["ab", 1],
    "group_id": ["x", 1.5],
    "junk": [1],
}
CREATES = ["create", "create", "create", "create_limited", "create_args", "upsert_code", "upsert_condition",
           "upsert_skipped", "upsert_atomic", "create_hooks", "create_hooks", "create_traced", "create_no_transaction",
           "create_manual", "create_manual_bulk", "create_select", "create_handled",
           "create_builtin_hooks"]
UPDATES = ["update", "update", "update_deep", "update_loose", "update_upgrade", "bump", "increment",
           "lock", "lock_loose", "only_active", "update_args", "update_hooks", "update_late", "update_checked",
           "update_early", "update_traced", "update_not_atomic", "update_no_transaction",
           "update_manual", "update_manual_bulk", "update_handled", "update_batches", "update_select",
           "update_min_atomic", "update_min_stream",
           "update_builtin_hooks_loose"]
DESTROYS = ["destroy", "destroy_loose", "destroy_guarded", "destroy_hooks", "destroy_late",
            "destroy_lock", "destroy_only_active", "soft", "soft_loose", "destroy_manual",
            "destroy_manual_bulk", "destroy_cascading", "destroy_handled"]
HOOKS = ["change", "batch_change", "before_batch", "after_batch", "before_transaction", "before_action",
         "after_action", "after_transaction", "validate", "batch_validate", "manual", "after_action()"]
ATOMIC = ["upsert_atomic", "bump", "increment", "lock", "lock_loose", "update_checked", "update_not_atomic", "destroy_lock"]
ACCEPTED = {
    "create_limited": ["id", "name", "qty", "price"], "create_args": ["id", "name"],
    "update_deep": ["detail", "details", "name"], "bump": [], "increment": ["name"],
    "update_checked": ["qty"], "lock": ["name", "qty"], "lock_loose": ["name", "qty"], "only_active": ["name", "qty"],
    "update_min_atomic": ["name", "code", "kind", "qty", "active"],
    "update_min_stream": ["name", "code", "kind", "qty", "active"],
    "update_args": ["name"], "soft": ["qty"], "soft_loose": ["qty"],
}
FLAT = ["update", "update_late", "update_batches", "update_select"]


def input_for(g, action, bad=0.08):
    if action in ACCEPTED:
        names = ACCEPTED[action]
        input = {name: g.value(name, bad) for name in g.some(names)}
        if action.startswith("create") and g.maybe(0.9):
            input["name"] = g.value("name", bad)
    elif action in DESTROYS:
        input = {}
    else:
        input = g.item(bad, required=action in CREATES)
        if action in UPDATES:
            input.pop("id", None)
        if action in FLAT:
            input.pop("detail", None)
            input.pop("details", None)
    if action in ("create_args", "update_args"):
        if g.maybe(0.9):
            input["amount"] = g.pick(1, 5, "7", 13, 0, None)
        if g.maybe(0.5):
            input["label"] = g.pick("x", "y", "z", "dflt", None, 5)
        if g.maybe(0.1):
            input["flag"] = g.maybe()
        if g.maybe(0.2):
            input["list"] = g.pick([1], [], ["2", 3], None, ["x"])
    if action == "bump" and g.maybe(0.7):
        input["by"] = g.pick(1, 5, 50, -10, None, "x")
    if action == "create_limited" and g.maybe(0.2):
        input["junk"] = 1
    if action == "destroy_guarded" and g.maybe(0.9):
        input["reason"] = g.pick("ok", "ok", "no", None, 5)
    return g.keys(input)


def without_id(input):
    """The original loses records whose primary key is changed."""
    if "$map" in input:
        return {"$map": [pair for pair in input["$map"] if pair[0] != ":id"]}
    return {name: value for name, value in input.items() if name != "id"}


def with_own_id(input, index):
    """Records of a batch with the same id end in internal errors."""
    def own(name, value):
        return 7 + index if name in ("id", ":id") and value in GOOD["id"] else value

    if "$map" in input:
        return {"$map": [[name, own(name, value)] for name, value in input["$map"]]}
    return {name: own(name, value) for name, value in input.items()}


def with_code(input, index, strict):
    """Records of a batch must not be the same, which most databases refuse. Invalid names need the order
    that only maps with strings as keys have."""
    name = {"code": f"C{index + 1}", "name": f"item{index + 1}", "day": f"2020-01-0{index + 1}"}
    if "$map" in input and strict:
        input = {key[1:]: value for key, value in input["$map"]}
    if "$map" in input:
        return {"$map": [pair for pair in input["$map"] if pair[0][1:] not in name]
                + [[":" + key, value] for key, value in name.items()]}
    return {**input, **name}


def upsert_options(g, options, bulk=False, skipped=False):
    options["upsert?"] = True
    if g.maybe(0.8):
        options["upsert_identity"] = g.pick(":code", ":code", ":name_in_group", ":active_day")
    if bulk or g.maybe(0.5):
        options["upsert_fields"] = g.pick(
            [":qty"], [":qty", ":kind"], [], {"$tuple": [":replace", [":name"]]},
            {"$tuple": [":replace_all_except", [":id", ":version"]]})
    if g.maybe(0.3):
        options["upsert_condition"] = {"$expr": g.pick("active", "qty<50", "upsert qty", "false")}
    if g.maybe(0.2):
        options["return_skipped_upsert?"] = True
    # Bulk creates of the original ignore the one together with the other.
    if g.maybe(0.2) and not (bulk and (skipped or "return_skipped_upsert?" in options)):
        options["touch_update_defaults?"] = g.maybe()


def create(g, ids):
    action = g.pick(*g.actions(CREATES))
    options = g.options(ids, g.hooks(), return_notifications=0.1, rollback_on_error=0.05)
    if g.maybe(0.12):
        upsert_options(g, options)
    if g.maybe(0.05):
        options["private_arguments"] = {"flag": g.maybe()}
    if g.maybe(0.05):
        options["skip_unknown_inputs"] = g.pick(":*", ["junk", ":junk"])
    input = input_for(g, action)
    if "upsert?" in options or action.startswith("upsert"):
        input = without_id(input)
    op = {"op": "create", "resource": "Item", "action": action, "input": input, "options": options}
    if "upsert?" in options or g.maybe(0.1):
        g.add_steps(op)
    return op


def update(g, ids):
    action = g.pick(*g.actions(UPDATES))
    options = g.options(ids, g.hooks(), return_notifications=0.1, rollback_on_error=0.05,
                        atomic_upgrade=0.15)
    op = {"op": "update", "record": g.reference(ids), "action": action, "input": input_for(g, action),
          "options": options}
    if g.maybe(0.15):
        g.add_steps(op)
    return op


def destroy(g, ids):
    action = g.pick(*g.actions(DESTROYS))
    options = g.options(ids, g.hooks(), return_notifications=0.1, rollback_on_error=0.05,
                        return_destroyed=0.4)
    options.pop("select", None)
    op = {"op": "destroy", "record": g.reference(ids), "action": action, "input": input_for(g, action),
          "options": options}
    if g.maybe(0.15):
        g.add_steps(op)
    return op


@kind
def single(g):
    """Creates, updates and destroys of single records."""
    count = g.r.randint(1, 5)
    ids = list(range(1, count + 1)) + [1000, 2000]
    ops = [globals()[g.weighted(create=4, update=5, destroy=2)](g, ids) for _ in range(g.r.randint(1, 5))]
    return {"seed": g.seed(count, rich=g.maybe(0.2)), "ops": ops}


def bulk_options(g, ids, op):
    """Options that all bulk actions have."""
    options = g.options(ids, g.hooks(), op["action"], return_records=0.6, return_errors=0.4, stop_on_error=0.4,
                        notify=0.4, return_notifications=0.25, sorted=0.3, rollback_on_error=0.15)
    if g.maybe(0.35):
        options["batch_size"] = g.pick(1, 2, 3, 100)
    if g.maybe(0.35):
        options["transaction"] = g.pick(":all", ":batch", False)
    if g.layer == "Mnesia" and options.get("transaction") == ":all":
        # The original crashes when a hook replaces an error that ended the transaction.
        options.get("context", {}).get("spec", {}).pop("set", None)
    if options.get("context") and g.maybe(0.1):
        options["context"]["shared"] = {"extra": 1}
    return options


def strategies(g, options, action):
    if g.maybe(0.8):
        strategies = [":atomic", ":atomic_batches", ":stream"]
        options["strategy"] = g.pick([":stream"], [":atomic", ":stream"], g.some(strategies, 1), strategies,
                                     g.pick(*strategies))
    if g.maybe(0.6):
        options["allow_stream_with"] = g.pick(":full_read", ":full_read", ":offset", ":keyset")
    if g.maybe(0.1):
        options["stream_batch_size"] = g.pick(1, 2, 5)
    if g.maybe(0.15):
        options["filter"] = {"$expr": g.pick("active", "qty<50", "kind==a", "qty>10")}
    if g.maybe(0.05):
        options["read_action"] = g.pick(":active", ":paged")


def target(g, op, ids):
    """Records, or a query for them."""
    if g.maybe(0.5):
        op["records"] = [g.reference([id]) for id in g.some(ids, 1)]
        if g.maybe(0.05):
            op["records"].append(op["records"][0])
        return
    query = {}
    if g.maybe(0.6):
        query["filter"] = g.pick({"$expr": "active"}, {"$expr": "qty>10"}, {"$expr": "id in 1,2,3"},
                                 {"$kw": [["kind", ":a"]]}, {"$kw": [["qty", {"$kw": [["less_than", 60]]}]]})
    if g.maybe(0.1):
        query["action"] = g.pick("active", "read")
    # The table has no defined order
    if g.layer == "Mnesia" or g.maybe(0.3):
        query["sort"] = {"$kw": [["id", g.pick(":asc", ":desc")]]}
    if g.maybe(0.2):
        query["limit"] = g.pick(1, 2, 3)
        # The original skips records before every batch that it reads.
        if g.maybe(0.3) and not {"batch_size", "stream_batch_size"} & set(op["options"]):
            query["offset"] = 1
    op["query"] = query


def bulk_create(g, ids):
    action = g.pick(*g.actions(CREATES))
    op = {"op": "bulk_create", "resource": "Item", "action": action}
    op["inputs"] = [input_for(g, action, 0.03) for _ in range(g.r.randint(0, 5))]
    # The ids that the records of the first operations get
    op["options"] = options = bulk_options(g, g.pick([1000, 1001, 1002], [2000, 2001, 2002]), op)
    if g.maybe(0.15) and action != "create_manual":
        upsert_options(g, options, bulk=True, skipped=action == "upsert_skipped")
    op["inputs"] = [with_own_id(input, index) for index, input in enumerate(op["inputs"])]
    if "upsert?" in options or action.startswith("upsert"):
        op["inputs"] = [with_code(without_id(input), index, action in ACCEPTED)
                        for index, input in enumerate(op["inputs"])]
        if action == "upsert_skipped" or "return_skipped_upsert?" in options or g.layer == "Mnesia":
            # The original does not tell the data layer about the identity.
            if options.pop("upsert_identity", None) and action not in ACCEPTED:
                options["upsert_identity"] = ":code"
        if g.layer == "Mnesia":
            if action == "upsert_condition" or "upsert_condition" in options:
                # The original always returns them.
                options["return_skipped_upsert?"] = True
                options.pop("touch_update_defaults?", None)
            if action == "upsert_skipped" or "return_skipped_upsert?" in options:
                # What the original throws to stop becomes the text of the error in a transaction.
                options["transaction"] = False
    if g.maybe(0.05):
        options["skip_unknown_inputs"] = ":*"
    if g.maybe(0.05):
        options["private_arguments"] = {"flag": g.maybe()}
    return op


def with_by(g, action, input):
    """The original does not use the default of an argument in templates of streams, nor casts it."""
    if action == "bump" and not input.get("by") in (1, 5, 50, -10):
        return {"by": g.pick(1, 5, 50, -10)}
    return input


def bulk_update(g, ids):
    action = g.pick(*g.actions(UPDATES))
    input = with_by(g, action, input_for(g, action, 0.03))
    op = {"op": "bulk_update", "resource": "Item", "action": action, "input": input}
    op["options"] = options = bulk_options(g, ids, op)
    strategies(g, options, action)
    if g.maybe(0.1) and g.layer != "Mnesia":
        options["atomic_update"] = {g.pick("qty", "qty", "internal"): {"$expr": "7"}}
    target(g, op, ids)
    return op


def bulk_destroy(g, ids):
    action = g.pick(*g.actions(DESTROYS))
    op = {"op": "bulk_destroy", "resource": "Item", "action": action, "input": input_for(g, action, 0.03)}
    op["options"] = options = bulk_options(g, ids, op)
    strategies(g, options, action)
    target(g, op, ids)
    return op


def update_many(g, ids):
    action = g.pick(*g.actions(UPDATES))
    inputs = []
    for id in g.some(ids, 1):
        who = {"$record": g.reference([id])} if g.maybe(0.5) else g.pick(id, id, {"$map": [[":id", id]]}, 555)
        inputs.append([who, with_by(g, action, input_for(g, action, 0.03))])
    op = {"op": "update_many", "resource": "Item", "action": action, "inputs": inputs}
    options = bulk_options(g, ids, op)
    allowed = ("context", "return_records?", "return_errors?", "notify?", "return_notifications?",
               "batch_size", "select")
    op["options"] = {name: value for name, value in options.items() if name in allowed}
    if g.maybe(0.7):
        op["options"]["strategy"] = g.pick([":stream"], [":atomic", ":stream"], [":atomic_batches"], [":atomic"],
                                           [":atomic", ":atomic_batches", ":stream"])
    return op


def bulk_scenario(g, function):
    count = g.r.randint(1, 6)
    ids = list(range(1, count + 1))
    ops = [function(g, ids) for _ in range(g.r.randint(1, 3))]
    return {"seed": g.seed(count, rich=g.maybe(0.15)), "ops": ops}


@kind
def bulk_creates(g):
    """Bulk creates with all options."""
    return bulk_scenario(g, bulk_create)


@kind
def bulk_updates(g):
    """Bulk updates of records and queries, with all strategies and options."""
    return bulk_scenario(g, bulk_update)


@kind
def bulk_destroys(g):
    """Bulk destroys of records and queries, with all strategies and options."""
    return bulk_scenario(g, bulk_destroy)


@kind
def many_updates(g):
    """`update_many`, with an input for each record."""
    return bulk_scenario(g, update_many)


# ---------------------------------------------------------------------------- managed relationships

NOTES = {
    "keys": ["body"],
    "on_lookup": [":ignore", ":relate", [":relate", ":update"], [":relate", ":update", ":open"],
                  [":relate", ":update", {"$expr": "state==open"}], ":relate_and_update",
                  [":relate_and_update", ":update"], [":relate_and_update", ":update_alt", ":open"]],
    "on_no_match": [":ignore", ":match", ":create", [":create", ":create_alt"], ":error"],
    "on_match": [":ignore", ":update", [":update", ":update_alt"], [":update", ":update_strict"], ":destroy",
                 [":destroy", ":soft"], ":error", ":no_match", ":missing", ":unrelate", [":unrelate", ":update"]],
    "on_missing": [":ignore", ":destroy", [":destroy", ":soft"], ":error", ":unrelate", [":unrelate", ":update"]],
}
LABELS = {
    "keys": ["name"],
    "on_lookup": [":ignore", ":relate", [":relate", ":create"], [":relate", ":create_heavy", ":visible"],
                  [":relate", ":create", {"$expr": "hidden==false"}],
                  [":relate", ":create", {"$expr": "hidden==false"}, [":weight"]], ":relate_and_update",
                  [":relate_and_update", ":create"], [":relate_and_update", ":create", ":visible", [":weight"]],
                  [":relate_and_update", ":create", ":read", ":*"]],
    "on_no_match": [":ignore", ":match", ":create", [":create", ":create_hidden"],
                    [":create", ":create", ":create", [":weight"]], [":create", ":create", ":create_heavy", []],
                    ":error"],
    "on_match": [":ignore", ":update", [":update", ":hide"], [":update", ":update", ":update", [":weight"]],
                 ":update_join", [":update_join", ":update"], [":update_join", ":update", [":weight"]],
                 [":update_join", ":update_heavy", []], ":destroy", [":destroy", ":destroy_alt"],
                 [":destroy", ":destroy", ":destroy_alt"], ":error", ":no_match", ":missing", ":unrelate",
                 [":unrelate", ":destroy_alt"]],
    "on_missing": [":ignore", ":destroy", [":destroy", ":destroy", ":destroy_alt"], ":error", ":unrelate",
                   [":unrelate", ":destroy_alt"]],
}
PROFILE = {
    "keys": [],
    "on_lookup": [":ignore", ":relate", [":relate", ":update"], ":relate_and_update"],
    "on_no_match": [":ignore", ":match", ":create", [":create", ":create"], ":error"],
    "on_match": [":ignore", ":update", [":update", ":update"], ":destroy", ":error", ":no_match", ":missing",
                 ":unrelate", [":unrelate", ":update"]],
    "on_missing": [":ignore", ":destroy", ":error", ":unrelate", [":unrelate", ":update"]],
}
GROUP = {
    "keys": ["title"],
    "on_lookup": [":ignore", ":relate", ":relate_and_update"],
    "on_no_match": [":ignore", ":match", ":create", [":create", ":create"], ":error"],
    "on_match": [":ignore", ":update", [":update", ":update_alt"], ":error", ":no_match", ":missing", ":unrelate"],
    "on_missing": [":ignore", ":error", ":unrelate"],
}
ITEMS = {
    "keys": ["code"],
    "on_lookup": [":ignore", ":relate", [":relate", ":update_loose"], [":relate", ":update_loose", ":active"],
                  [":relate_and_update", ":update_loose"]],
    "on_no_match": [":ignore", ":match", ":create", [":create", ":create_limited"], ":error"],
    "on_match": [":ignore", [":update", ":update_loose"], [":update", ":update_hooks"], [":destroy", ":destroy_loose"],
                 [":destroy", ":soft_loose"], ":error", ":no_match", ":missing", [":unrelate", ":update_loose"]],
    "on_missing": [":ignore", [":destroy", ":destroy_hooks"], ":error", [":unrelate", ":update_loose"]],
}
MANAGED = {"notes": NOTES, "labels": LABELS, "profile": PROFILE, "group": GROUP}
TYPES = [":append_and_remove", ":append", ":remove", ":direct_control", ":create"]


def instruction(option):
    return {"$tuple": option} if isinstance(option, list) else option


def manage_options(g, name):
    """Options of `manage_relationship`."""
    about = ITEMS if name == "items" else MANAGED[name]
    options = []
    if g.maybe(0.45):
        options.append(["type", g.pick(*TYPES)])
    chance = 0.15 if options else 0.7
    for option in ("on_lookup", "on_no_match", "on_match", "on_missing"):
        if g.maybe(chance):
            options.append([option, instruction(g.pick(*about[option]))])
    if about["keys"] and g.maybe(0.35):
        key = ":" + about["keys"][0]
        options.append(["use_identities", g.pick([key], [":_primary_key", key], [key, ":_primary_key"],
                                                 [":_primary_key"])])
    if name == "notes" and g.maybe(0.15):
        options.append(["order_is_key", ":pos"])
    if name == "labels" and g.maybe(0.2):
        options.append(["join_keys", [":weight"]])
    if g.maybe(0.1):
        options.append(["error_path", g.pick(":other", "text", [":a", 1])])
    if g.maybe(0.08):
        options.append(["bulk?", True])
    if g.maybe(0.05):
        options.append(["ignore?", True])
    if g.maybe(0.1):
        options.append(["meta", {"$kw": [["id", ":x"]]}])
    return options


def related(g, name, options):
    """An input for a related record."""
    id = g.pick(1, 2, 3, 4, 5, 6, 20)
    atoms = g.maybe(0.3)
    input = {}
    if g.maybe(0.75):
        input["id"] = g.pick(id, id, str(id))
    if name == "notes":
        if g.maybe(0.75):
            input["body"] = g.pick(f"n{id}", f"n{id}", "new", "other", "bad", "x", None)
        if g.maybe(0.4):
            input["pos"] = g.pick(1, 7, "9", None, "x")
        if g.maybe(0.2):
            input["state"] = g.pick("done", "open", "nothing")
    elif name == "labels":
        if g.maybe(0.75):
            input["name"] = g.pick(f"l{id}", f"l{id}", "fresh", "x", None)
        if g.maybe(0.3):
            input["weight"] = g.pick(5, 9, 99, "x")
        if g.maybe(0.1):
            input["hidden"] = True
    elif name == "items":
        if g.maybe(0.75):
            input["name"] = g.pick(f"item{id}", "new", "x", None)
        if g.maybe(0.6):
            input["code"] = g.pick(f"C{id}", "fresh")
        if g.maybe(0.4):
            input["qty"] = g.pick(1, 41, "9")
    elif name == "profile":
        if g.maybe(0.8):
            input["bio"] = g.pick("bio", "other", "much too long", None)
    else:
        if g.maybe(0.8):
            input["title"] = g.pick(f"g{id}", "fresh", "x", None)
        if g.maybe(0.3):
            input["size"] = g.pick(3, "4", "x")
    invalid = [value for key, value in input.items() if value in ("x", None, "nothing", 99, "much too long")]
    if atoms and len(invalid) < 2:
        return {"$map": [[":" + key, value] for key, value in input.items()]}
    return input


def managed_value(g, name, options):
    """One or many related records: maps, keys or the records themselves."""
    many = name in ("notes", "labels", "items")
    keys = ITEMS["keys"] if name == "items" else MANAGED[name]["keys"]
    plain = ["id"] + (keys if g.maybe(0.5) else [])
    table = {"notes": "Note", "labels": "Label", "profile": "Profile", "group": "Group", "items": "Item"}[name]
    # Errors show the time at which items were updated.
    form = g.weighted(maps=6, keys=2, **({"records": 1} if name != "items" else {}))

    def one():
        if form == "keys":
            key = g.pick(*plain)
            if key != "id" and not any(option[0] == "value_is_key" for option in options):
                options.append(["value_is_key", ":" + key])
                # The original does not recognize related records without it.
                options[:] = [option for option in options if option[0] != "use_identities"]
                options.append(["use_identities", [":" + key, ":_primary_key"]])
            keyed = next((option[1] for option in options if option[0] == "value_is_key"), ":id")
            id = g.pick(1, 2, 3, 4, 30)
            return id if keyed == ":id" else f"{ {'notes': 'n', 'labels': 'l', 'group': 'g', 'items': 'C'}[name]}{id}"
        if form == "records":
            return {"$record": [table, 1, 0]} if name != "notes" or g.maybe() else related(g, name, options)
        return related(g, name, options)

    if many:
        items = [one() for _ in range(g.r.randint(0, 4))]
        return None if g.maybe(0.03) else items
    return None if g.maybe(0.15) else [one()] if g.maybe(0.05) else one()


def manage(g, name, order):
    options = manage_options(g, name)
    value = managed_value(g, name, options)
    if g.maybe(0.1):
        # The original refuses an empty list, does not find what `value_is_key` is about, and needs texts.
        texts = value if isinstance(value, list) else [value]
        if texts and all(isinstance(item, dict) and not any(key[0] == "$" for key in item) for item in texts):
            options.append(["eager_validate?", True])
            for item in texts:
                if "id" in item:
                    item["id"] = int(item["id"])
    if order is not None:
        # Without it, their order is not defined.
        meta = next((option for option in options if option[0] == "meta"), None)
        if not meta:
            meta = ["meta", {"$kw": []}]
            options.append(meta)
        meta[1]["$kw"].append(["order", order])
    return [":" + name, value, {"$kw": options}]


def with_arguments(g, ids):
    """Actions whose arguments are the input for related records. The order of several is not defined."""
    name = g.pick(*[name for name in MANAGED if g.layer != "Mnesia" or name != "profile"])
    arguments = {name: managed_value(g, name, [])}
    if name in ("profile", "group") and isinstance(arguments[name], list):
        arguments[name] = arguments[name][0]
    for name, value in arguments.items():
        items = value if isinstance(value, list) else [value]
        if any(isinstance(item, (int, str)) or isinstance(item, dict) and "$record" in item for item in items):
            arguments[name] = [related(g, name, [])] if name in ("notes", "labels") else related(g, name, [])
    if g.maybe():
        return {"op": "update", "record": ["Item", g.pick(*ids), 0], "action": "relate", "input": arguments, "options": {}}
    return {"op": "create", "resource": "Item", "action": "create_related", "input": {"name": "made", **arguments},
            "options": {}}


def managing_items(g):
    """The other side of a relationship: the items of a group."""
    options = {"context": {"spec": {"manage": [manage(g, "items", None)]}}}
    if g.maybe():
        return {"op": "update", "record": ["Group", g.pick(1, 2), 0], "action": "manage", "input": {}, "options": options}
    return {"op": "create", "resource": "Group", "action": "create_manage", "input": {"title": "made"}, "options": options}


def managing(g, ids):
    """An operation on an item that manages its relationships."""
    if g.maybe(0.1):
        return with_arguments(g, ids)
    if g.maybe(0.15):
        return managing_items(g)
    names = [g.pick(*MANAGED)] if g.maybe(0.8) else [g.pick(*MANAGED), g.pick(*MANAGED)]
    orders = [None] if len(names) == 1 else g.r.sample([1, 2, 3], 2)
    spec = {"manage": [manage(g, name, order) for name, order in zip(names, orders)]}
    options = {"context": {"spec": spec}}
    if g.maybe(0.3):
        options["return_notifications?"] = True
    if g.maybe(0.2):
        # With several profiles, any of them can be the one that is loaded from Mnesia.
        options["load"] = g.some([":notes", ":labels", ":group"] + [":profile"] * (g.layer != "Mnesia"), 1, 2)
    kind = g.weighted(update=6, create=3, bulk_update=1, bulk_create=1)
    input = {"qty": g.pick(1, 2, 3)} if g.maybe(0.5) else {}
    if kind == "update":
        return {"op": kind, "record": ["Item", g.pick(*ids), 0], "action": "manage", "input": input, "options": options}
    if kind == "create":
        return {"op": kind, "resource": "Item", "action": "create_manage", "input": {"name": "made", **input},
                "options": options}
    options.pop("return_notifications?", None)
    options.update({name: g.maybe() for name in ("return_records?", "notify?", "stop_on_error?") if g.maybe(0.5)})
    if g.maybe(0.3):
        options["transaction"] = g.pick(":all", ":batch", False)
    if kind == "bulk_update":
        options["strategy"] = [":stream"]
        return {"op": kind, "resource": "Item", "action": "manage", "input": input, "options": options,
                "records": [["Item", id, 0] for id in g.some(ids, 1, 3)]}
    return {"op": kind, "resource": "Item", "action": "create_manage", "options": options,
            "inputs": [{"name": f"made{index}", **input} for index in range(g.r.randint(1, 3))]}


@kind
def managed(g):
    """Managed relationships with every combination of options."""
    count = g.r.randint(1, 3)
    ids = list(range(1, count + 1))
    seeds = [seed for seed in g.seed(count, rich=True) if seed[0] in ("Group", "Item")]
    notes = g.r.randint(0, 5)
    seeds += [["Note", {"id": id, "body": f"n{id}", "pos": id, "state": g.pick(":open", ":open", ":done"),
                        "item_id": g.pick(1, 1, None, *ids)}] for id in range(1, notes + 1)]
    labels = g.r.randint(0, 5)
    seeds += [["Label", {"id": id, "name": f"l{id}", "hidden": g.maybe(0.2)}] for id in range(1, labels + 1)]
    seeds += [["ItemLabel", {"item_id": item, "label_id": label, "weight": 2}]
              for item in ids for label in g.some(range(1, labels + 1), 0, 3)]
    seeds += [["Profile", {"id": item, "bio": f"p{item}", "item_id": item}] for item in ids if g.maybe(0.5)]
    return {"seed": seeds, "ops": [managing(g, ids) for _ in range(g.r.randint(1, 3))]}


# --------------------------------------------------------------------------------------- the rest


@kind
def generic(g):
    """Generic actions with typed arguments and results."""
    def one():
        action = g.pick("echo", "typed", "typed", "struct", "effect", "hooked", "hooked_transaction")
        value = {
            "echo": ["text", 5, None, [1, "a"], {"a": 1}, {"$dec": "1.5"}, {"$record": ["Item", 1, 0]}],
            "typed": [2, 5, "7", 100, 101, 13, 1, None, "x", 1.5],
            "struct": [{"label": "ab"}, {"$map": [[":label", "ab"], [":size", 3]]}, {"size": 2}, None, 5,
                       {"$detail": {"$map": [[":key", 1], [":label", "rec"], [":size", 2]]}}, {"label": "toolong"}],
            "effect": ["y", None, 5, ["a"]],
            "hooked": ["y", None],
            "hooked_transaction": ["y", None],
        }[action]
        input = {}
        if g.maybe(0.9):
            input["value"] = g.pick(*value)
        if g.maybe(0.5):
            # The original does not take notifications of actions without a result.
            input["mode"] = g.pick("error", "text_error", "nothing", "gone", *(["notify"] if action != "effect" else []))
        if action == "typed" and g.maybe(0.2):
            input["detail"] = g.pick({"label": "ab"}, {"size": 2}, None)
        if g.maybe(0.05):
            input["junk"] = 1
        if g.maybe(0.3) and "junk" not in input and "mode" not in input and "detail" not in input:
            input = {"$map": [[":" + key, value] for key, value in input.items()]}
        options = {}
        if g.maybe(0.1):
            options["skip_unknown_inputs"] = ":*"
        if action.startswith("hooked"):
            # The original also runs the action when a hook before the transaction adds an error.
            points = ["before_action", "after_action", "after_transaction"]
            spec = {}
            if g.maybe(0.6):
                spec["fail"] = {point: g.some(["one", "two"], 1) for point in g.some(points, 1, 2)}
            if g.maybe(0.4):
                spec["notify"] = g.some(["before_action", "after_action"], 1)
            if spec:
                options["context"] = {"spec": spec}
            if g.layer == "Mnesia" and "mode" in input:
                # Other errors are shown as reasons of an exit.
                input["mode"] = "error"
        return {"op": "action", "resource": "Item", "action": action, "input": input, "options": options}

    return {"seed": g.seed(1), "ops": [one() for _ in range(g.r.randint(1, 4))]}


@kind
def streams(g):
    """Bulk actions with `return_stream?`."""
    def one(g, ids):
        op = g.pick(bulk_create, bulk_update, bulk_destroy)(g, ids)
        options = op["options"]
        for name in ("sorted?", "transaction", "stop_on_error?"):
            options.pop(name, None)
        if g.maybe(0.3):
            options["transaction"] = g.pick(":batch", False)
        if op["op"] == "bulk_update" or op["action"].startswith("soft"):
            # The original puts the notifications to send into the stream.
            options.pop("notify?", None)
        options["return_stream?"] = True
        return op

    return bulk_scenario(g, one)


CASCADES = ["cascade", "cascade", "cascade_before", "cascade_quiet"]


@kind
def cascades(g):
    """Destroys and updates of a group that also affect its items."""
    def one():
        id = g.pick(1, 1, 2, 3)
        options = {}
        if g.maybe(0.4):
            options["return_notifications?"] = True
        if g.maybe(0.3):
            options["context"] = {"shared": {"extra": 1}}
        if g.maybe(0.3):
            input = {"qty": g.pick(5, 200, None)} if g.maybe(0.8) else {}
            return {"op": "update", "record": ["Group", id, 0], "action": "cascade_update", "input": input,
                    "options": options}
        if g.maybe(0.5):
            if g.maybe():
                options["return_destroyed?"] = True
            return {"op": "destroy", "record": ["Group", id, 0], "action": g.pick(*CASCADES), "input": {},
                    "options": options}
        options.update({name: g.maybe() for name in ("return_records?", "notify?", "stop_on_error?") if g.maybe()})
        if g.maybe():
            options["strategy"] = g.pick([":stream"], [":atomic", ":stream"], [":atomic_batches"], [":atomic"])
        if g.maybe(0.3):
            options["transaction"] = g.pick(":all", ":batch", False)
        options["allow_stream_with"] = ":full_read"
        query = {"sort": {"$kw": [["id", ":asc"]]}}
        if g.maybe():
            query["filter"] = {"$expr": "id in 1,2,3"}
        return {"op": "bulk_destroy", "resource": "Group", "action": g.pick(*CASCADES), "input": {}, "query": query,
                "options": options}

    return {"seed": g.seed(g.r.randint(1, 6)), "ops": [one() for _ in range(g.r.randint(1, 3))]}


@kind
def transactions(g):
    """Several operations in one transaction, which can also be rolled back."""
    count = g.r.randint(1, 5)
    ids = list(range(1, count + 1))

    written = []

    def some(depth):
        ops = []
        for _ in range(g.r.randint(1, 3)):
            if depth < 2 and g.maybe(0.15):
                ops.append({"op": "transaction", "ops": some(depth + 1), "fail": g.maybe(0.3)})
            else:
                op = g.weighted(create=3, update=4, destroy=2, bulk_create=1, bulk_update=1, bulk_destroy=1, update_many=1)
                # The original writes stale records back completely in Mnesia.
                if g.layer == "Mnesia" and written:
                    op = "create"
                op = globals()[op](g, ids)
                # These crash the original in some cases, which can not be told from another failure here.
                if op["action"] in ("destroy_late", "update_checked"):
                    continue
                if op["op"] != "create":
                    written.append(op)
                # A hook that replaces the error of a rollback lets the original commit.
                spec = op["options"].get("context", {}).get("spec", {})
                spec.get("set", []).count("recover") and spec["set"].remove("recover")
                ops.append(op)
        return ops

    ops = [{"op": "transaction", "ops": some(0), "fail": g.maybe(0.25)} for _ in range(g.r.randint(1, 2))]
    return {"seed": g.seed(count), "ops": ops}


FLOW = {
    "name": ["ab", "abc", "Name", "item", "x y z", "caf\u00e9", " trimmed ", "", None],
    "title": ["A", "a", "b", "Title", "x y", None],
    "count": [0, 1, 2, 3, 5, 7, "5", -1, 10, None],
    "amount": [1, 5, "2.5", "3.0", {"$dec": "5.00"}, -1, None],
    "rate": [1.5, 0.0, 3, "2.5", None],
    "status": [":a", ":b", ":c", "a", "c", None],
    "flag": [True, False, "true", None],
    "day": ["2020-01-02", {"$date": "2020-01-03"}, None],
    "tags": [[], ["a"], ["a", "b", "a"], None],
    "token": ["abc", "secret", "\u00e9\u00e9", None],
    "text": ["ab", "name", "Name", "a b", "caf\u00e9", None],
    "num": [1, 3, 5, "5", 0, 10, None],
    "again": ["ab", "name", "Name", None],
}
FLOW_BAD = {"count": ["x"], "status": [":z"], "num": ["x"], "name": ["much too long a name for it"], "junk": [1]}


def flow_actions():
    text = pathlib.Path(__file__).with_name("flow.dsl").read_text()
    return {type: re.findall(rf"^  {type} :(\w+) do$", text, re.MULTILINE) for type in ("create", "update", "destroy")}


@kind
def flows(g):
    """Actions made of the changes and validations that come with Ash."""
    g.layer = "Ets"
    actions = flow_actions()
    count = g.r.randint(1, 4)
    ids = list(range(1, count + 1))

    def input(type):
        names = ["text", "num", "again"] if type == "destroy" else list(FLOW)
        chosen = g.some(names, 0, 7)
        chosen += [name for name in ("text", "num") if name not in chosen and g.maybe(0.8)]
        values = {name: g.pick(*FLOW[name]) for name in chosen}
        if "text" in values and g.maybe(0.5):
            values["again"] = values["text"]
        if g.maybe(0.08):
            name = g.pick(*[name for name in FLOW_BAD if name in names + ["junk"]])
            values[name] = g.pick(*FLOW_BAD[name])
        return values

    def one():
        type = g.weighted(create=3, update=5, destroy=1)
        action = g.pick(*actions[type])
        options = {}
        if g.maybe(0.6):
            if type == "create":
                return {"op": "create", "resource": "Flow", "action": action, "input": input(type), "options": options}
            if g.maybe(0.2):
                options["atomic_upgrade?"] = g.maybe()
            op = {"op": type, "record": ["Flow", g.r.choice(ids), g.pick(0, 0, 1)], "action": action,
                  "input": input(type), "options": options}
            if type == "destroy":
                options.pop("atomic_upgrade?", None)
                options["return_destroyed?"] = True
            return op
        options.update({"return_records?": True, "return_errors?": True, "notify?": g.maybe(0.3)})
        op = {"op": f"bulk_{type}", "resource": "Flow", "action": action, "options": options}
        if type == "create":
            return {**op, "inputs": [input(type) for _ in range(g.r.randint(1, 3))]}
        options["strategy"] = g.pick([":stream"], [":atomic", ":stream"], [":atomic_batches", ":stream"], [":atomic"],
                                     [":atomic", ":atomic_batches", ":stream"])
        options["allow_stream_with"] = ":full_read"
        op["input"] = input(type)
        # Templates of the original have the raw input in streams.
        op["input"]["num"] = g.pick(*[num for num in FLOW["num"] if isinstance(num, int)])
        op["input"].setdefault("text", g.pick(*FLOW["text"]))
        if g.maybe():
            return {**op, "records": [["Flow", id, 0] for id in g.some(ids, 1)]}
        return {**op, "query": {"filter": {"$expr": g.pick("id in 1,2,3", "count>0")}}}

    seeds = []
    for id in ids:
        fields = {name: g.pick(*FLOW[name]) for name in g.some(["name", "title", "tags", "token", "day"], 0, 4)}
        seeds.append(["Flow", {"id": id, "count": g.pick(0, 1, 3, 5, 7), "status": g.pick(":a", ":b", ":c"),
                               "flag": g.maybe(), **fields}])
    return {"seed": seeds, "ops": [one() for _ in range(g.r.randint(1, 4))]}


@kind
def tenants(g):
    """Records that belong to tenants, and actors."""
    g.layer = g.pick("Ets", "Tx")
    separate = g.maybe(0.3)
    names = ["t1", "t2"] if separate else [1, 2]
    ids = [1, 2, 3, 4]

    def tenant(none=0.1):
        return None if g.maybe(none) else g.pick(names[0], names[0], names[1])

    def options(op, **values):
        values = {name: value for name, value in values.items() if value is not None}
        if g.maybe(0.3):
            values["actor"] = {"$record": ["Group", g.pick(1, 2), 0]}
        if g.maybe(0.15):
            values["load"] = [g.pick(":pages", ":owner")] if op["resource"] == "Doc" else []
        if op["op"].startswith("bulk"):
            values.update({name: g.maybe(0.8) for name in ("return_records?", "return_errors?", "notify?") if g.maybe(0.8)})
            if g.maybe(0.3):
                values["batch_size"] = 1
            if g.maybe(0.2):
                values["transaction"] = g.pick(":all", False)
        elif g.maybe(0.1):
            values["return_notifications?"] = True
        return values

    def fields(resource, own=True):
        pool = {
            "Doc": {"title": ["ab", "doc1", "doc2", "new", "x"], "code": ["c1", "c2", None], "size": [1, 5, 101],
                    "org": [1, 2], "owner_id": [1, 9]},
            "Page": {"body": ["b1", "b2", "new", "toolong"], "org": [1, 2, None], "doc_id": [1, 2]},
            "Memo": {"text": ["m1", "m2", "new"], "size": [1, 5]},
        }[resource]
        chosen = {name: g.pick(*values) for name, values in pool.items() if g.maybe(0.35)}
        if not own:
            chosen = {name: value for name, value in chosen.items() if name in ("title", "size", "body", "text")}
        return chosen

    def pages():
        return [{"body": g.pick("n1", "n2", "b1"), **({"id": g.pick(1, 2, 3)} if g.maybe(0.4) else {})}
                for _ in range(g.r.randint(0, 2))]

    def one():
        resource = "Memo" if separate else g.pick("Doc", "Doc", "Doc", "Page")
        creates = {"Doc": ["create", "create", "create_hooks", "upsert_title", "upsert_code", "create_pages", "create_owned",
                           "create_owned_or_not", "create_any"],
                   "Page": ["create", "upsert_body"], "Memo": ["create", "upsert_text"]}[resource]
        updates = {"Doc": ["update", "update_loose", "update_batch", "update_pages", "own", "update_any", "update_bypass", "update_org"],
                   "Page": ["update", "update_atomic"], "Memo": ["update", "update_loose"]}[resource]
        destroys = {"Doc": ["destroy", "destroy_loose", "destroy_pages", "soft"], "Page": ["destroy"],
                    "Memo": ["destroy", "destroy_loose"]}[resource]
        type = g.weighted(create=3, update=4, destroy=2)
        action = g.pick(*{"create": creates, "update": updates, "destroy": destroys}[type])

        def input():
            values = {} if type == "destroy" else fields(resource, type == "create")
            if type == "create":
                values.setdefault({"Doc": "title", "Page": "body", "Memo": "text"}[resource], g.pick("doc1", "b1", "other"))
            if action in ("create_pages", "create_owned", "create_owned_or_not"):
                values = {"title": values["title"]}
            if action == "own":
                values = {}
            if action in ("update_pages",):
                values.pop("size", None)
            if action == "update_atomic":
                values = {name: value for name, value in values.items() if name == "body"}
            if action == "update_org":
                values = {"org": g.pick(1, 2)}
            if action.endswith("_pages") and type != "destroy":
                values["pages"] = pages()
            return values

        def record():
            key = [g.pick(*names), g.pick(1, 2)] if separate else g.pick(*ids)
            # Destroys of the original only look at the tenant that a record was read for.
            if type == "destroy" and op["options"].get("tenant"):
                return [resource, key, 0, tenant(0)]
            return [resource, key, 0] + ([tenant(0.2)] if separate or g.maybe(0.6) else [])

        bulk = g.maybe(0.5)
        op = {"op": ("bulk_" if bulk else "") + type, "resource": resource, "action": action}
        given = tenant(0.25)
        op["options"] = options(op, tenant=given)
        if type == "create" and bulk:
            op["inputs"] = [input() for _ in range(g.r.randint(1, 3))]
            for index, values in enumerate(op["inputs"] if "upsert" in action else []):
                # Most databases refuse the same record twice.
                values.update({name: f"c{index + 1}" if name == "code" else f"new{index}"[g.pick(0, 3):] or "b1"
                               for name in ("title", "body", "text", "code") if name in values or name == action[7:]})
            return op
        op["input"] = input()
        if type == "create":
            return op
        if not bulk:
            op["record"] = record()
            return op
        op["options"]["strategy"] = g.pick([":stream"], [":atomic", ":stream"], [":atomic_batches", ":stream"], [":atomic"],
                                           [":atomic", ":atomic_batches", ":stream"])
        if g.maybe():
            records = {str(reference[1]): reference for reference in (record(), record())}
            op["records"] = list(records.values())
        else:
            op["query"] = {"sort": {"$kw": [["id", ":asc"]]}}
            if g.maybe(0.3):
                op["query"]["tenant"] = g.pick(*names)
        return op

    seeds = [["Group", {"id": id, "title": f"g{id}", "size": id}] for id in (1, 2)]
    if separate:
        seeds += [["Memo", {"$tenant": name, "id": id, "text": f"m{id}"}] for name in names for id in (1, 2) if g.maybe(0.8)]
    else:
        seeds += [["Doc", {"id": id, "org": org, "title": f"doc{(id + 1) // 2}", "code": g.pick(None, f"c{id}")}]
                  for id, org in zip(ids, (1, 2, 1, 2)) if g.maybe(0.8)]
        seeds += [["Page", {"id": id, "org": g.pick(1, 2, None), "body": f"b{id}", "doc_id": g.pick(1, 2, 3, None)}]
                  for id in (1, 2, 3)]
    return {"seed": seeds, "ops": [one() for _ in range(g.r.randint(1, 4))]}


def main():
    name, count, seed = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    names = list(KINDS) if name == "all" else [name]
    for index in range(count):
        kind = names[index % len(names)]
        g = Gen(f"{kind} {seed} {index}")
        body = KINDS[kind](g)
        scenario = {"id": f"{kind}/{seed}/{index}", "layer": g.layer, **body}
        print(json.dumps(scenario, separators=(",", ":")))


if __name__ == "__main__":
    main()
