"""Makes random scenarios: `generate.py <kind> <count> <seed>`, one JSON object per line.

`ets`, `mnesia` and `mixed` are about transactions and locks: two to four workers with operations on a few
records, and the order in which they take their steps. `timeouts` has a single worker, whose operations take
longer than they may. `hooks` has one, too, whose actions have many hooks.
"""

import json
import random
import sys

GROUPS = {"Account": "bank", "Entry": "bank", "Stock": "shop", "Plain": None, "Vault": "mnesia", "Item": "mnesia"}
KINDS = {
    "ets": ["Account"] * 5 + ["Entry"] * 3 + ["Stock"] * 2 + ["Plain"],
    "mnesia": ["Vault"] * 3 + ["Item"] * 2,
    "mixed": ["Account", "Account", "Entry", "Stock", "Vault", "Item", "Plain"],
}
WRITES = {"create", "update", "destroy", "bulk_create", "bulk_update", "bulk_destroy", "run"}


class Scope:
    """Where an operation is."""

    def __init__(self, resources, depth=0, open=(), innermost=None, raises=False, kills=True, hook=False, reads_only=False):
        self.resources, self.depth, self.open = resources, depth, frozenset(open)
        self.innermost = frozenset(innermost if innermost is not None else open)
        self.raises, self.kills, self.hook, self.reads_only = raises, kills, hook, reads_only

    def inside(self, **changes):
        fields = dict(self.__dict__, depth=self.depth + 1)
        fields.update(changes)
        return Scope(**fields)


def allowed(resources, scope, opened):
    """The resources that can be used after transactions of these groups were opened. In the original, a
    transaction of Mnesia catches the rollback of one of ETS around it, and returns a strange error."""
    around = scope.open - {"mnesia"}
    if "mnesia" not in opened or "mnesia" in scope.open or not around:
        return resources
    return [name for name in resources if GROUPS[name] not in around] or ["Vault"]


def chance(p):
    return random.random() < p


def ident():
    return random.choice([1, 1, 1, 2, 2, 3, 4])


def name():
    return random.choice(["a", "b", "c", "d", "e", None])


def values(key=False):
    fields = {}
    if key:
        fields["id"] = random.choice([1, 2, 3, 4, 5, 6, 7])
    if chance(0.5):
        fields["name"] = name()
    if chance(0.7) or not fields:
        fields["n"] = random.randint(0, 9)
    if chance(0.1):
        fields["ref"] = random.randint(1, 3)
    return fields


def ids():
    return sorted(random.sample([1, 2, 3, 4], random.randint(1, 3)))


def body(scope, least=1, most=3):
    return [operation(scope) for _ in range(random.randint(least, most))]


def ending(scope):
    """How a function can end early."""
    choice = random.random()
    if choice < 0.6:
        return {"op": "fail"}
    if choice < 0.75 and scope.open:
        groups = [name for name in GROUPS if GROUPS[name] in scope.open]
        return {"op": "rollback", "r": random.choice(groups)}
    if choice < 0.9 and scope.raises:
        return {"op": "raise"}
    if scope.kills and choice > 0.95:
        return {"op": "kill"}
    return {"op": "fail"}


def hooks(kind, resource, action, scope, bulk=False):
    group = GROUPS[resource]
    opened = {group} if action not in ("act_run", "act_read") and group else set()
    if action == "act_touching" and group:
        opened |= {"shop"}
    inner = scope.open | opened
    innermost = opened or scope.innermost
    found = {}
    names = ["before_action", "after_action", "before_transaction", "after_transaction", "around_transaction"]
    if kind in ("create", "update", "destroy"):
        names.append("around_action")
    if kind in ("update", "destroy") and group == "mnesia":
        # The original also overwrites what others have written before the transaction starts
        names = [name for name in names if name not in ("before_transaction", "around_transaction")]
    if kind == "read":
        names.append("authorize_results")
    if kind == "run":
        names.append("run")
    kills = scope.kills
    chosen = random.sample(names, random.randint(1, 2))
    if "after_transaction" in chosen or "around_transaction" in chosen:
        kills = False
    # The original commits what a read has written before it fails
    fails = kind != "read"
    # An update in Mnesia overwrites what its hooks have written to the record
    others = [name for name in scope.resources if name != resource or GROUPS[name] != "mnesia"]
    for hook in chosen:
        reads_only = kind == "read" or not others
        # The original forgets the notifications of these
        if action == "act_run_tx" and "transaction" in hook:
            reads_only = True
        # What other actions had sent before a bulk action stops at an error is forgotten, too
        if bulk and (hook == "after_transaction" or kind == "create"):
            reads_only = True
        place = {"open": inner, "innermost": innermost}
        if "transaction" in hook:
            place = {"open": scope.open, "innermost": scope.innermost}
        usable = others or scope.resources
        if "transaction" not in hook:
            usable = allowed(usable, scope, opened)
        within = scope.inside(
            **place, resources=usable, kills=kills, hook=True, reads_only=reads_only
        )
        ops = body(within, 1, 2)
        if hook in ("before_action", "after_action") and chance(0.2):
            ops.append({"op": "notify"})
        if fails and chance(0.2):
            ops.append(ending(within))
        # The original crashes when a hook of a read does this
        if hook == "after_transaction" and chance(0.2) and kind != "read":
            ops.append({"op": "rescue"})
        if hook.startswith("around"):
            at = random.randint(0, len(ops))
            found[hook] = [{"before": ops[:at], "after": ops[at:]}]
        elif hook == "run":
            found[hook] = ops
        else:
            found[hook] = [ops]
    return found


def bulk_options(resource):
    options = {"transaction": random.choice(["batch", "all", False])}
    if chance(0.4):
        options["return_records?"] = True
    if chance(0.3):
        options["stop_on_error?"] = True
    if chance(0.3):
        options["batch_size"] = 1
    return options


def act(resource, scope):
    # See `transact`
    if GROUPS[resource] in scope.open - scope.innermost:
        resource = random.choice([name for name in GROUPS if GROUPS[name] in scope.innermost])
    kind = random.choice(["update"] * 4 + ["create", "destroy", "run", "read"])
    # The original can not return an error from `act_run_tx` without a transaction
    action = {"run": random.choice(["act_run", "act_run_tx" if GROUPS[resource] else "act_run"]), "read": random.choice(["act_read", "act_read_tx"])}
    action = action.get(kind, "act_" + kind)
    # See `transact`
    if kind == "update" and chance(0.2) and not scope.open:
        action = "act_touching" if GROUPS[resource] != "mnesia" else "act_touching_item"
    op = {"op": kind, "r": resource, "action": action}
    if kind in ("update", "destroy"):
        op["id"] = ident()
    if kind in ("create", "update"):
        op["input"] = values(kind == "create")
    bulk = kind in ("create", "update", "destroy") and chance(0.15)
    op["hooks"] = hooks(kind, resource, action, scope, bulk)
    if bulk:
        op["op"] = "bulk_" + kind
        # The original sends what hooks return also when nothing is created. A failure after the transaction
        # ends the action, and not just one record.
        for hook, found in op["hooks"].items():
            if kind == "create" and not hook.startswith("around"):
                op["hooks"][hook] = [[step for step in ops if step["op"] != "notify"] for ops in found]
            if hook == "after_transaction":
                ends = ("fail", "raise", "rollback")
                op["hooks"][hook] = [[dict(step, must=False) for step in ops if step["op"] not in ends] for ops in found]
        op["opts"] = bulk_options(resource)
        if kind == "create":
            op["inputs"] = [dict(values(), id=key) for key in random.sample([1, 2, 3, 4, 5, 6, 7], random.randint(1, 2))]
            del op["input"]
        else:
            op["ids"] = random.sample([1, 2, 3, 4], random.randint(1, 2))
            op["opts"]["strategy"] = ["stream"]
            del op["id"]
    return op


def transact(scope):
    resources = random.sample(sorted(set(scope.resources)), 1)
    if chance(0.3):
        resources = sorted(set(random.choices(scope.resources, k=2)))
        random.shuffle(resources)
    if all(GROUPS[resource] is None for resource in resources):
        grouped = [name for name in scope.resources if GROUPS[name]]
        if not grouped:
            return {"op": "pause"}
        resources.append(random.choice(grouped))
    # An error ends all of these transactions. In the original, the ones that were already open go on when
    # another one is given up inside of them.
    if any(GROUPS[resource] in scope.open for resource in resources):
        resources = [resource for resource in scope.resources if GROUPS[resource] in scope.innermost][:2]
        if len({GROUPS[resource] for resource in resources}) > 1:
            resources = resources[:1]
        if not resources:
            return {"op": "pause"}
    # An error crashes the original when the first resource has no transactions. See `allowed` for Mnesia
    resources.sort(key=lambda resource: (GROUPS[resource] is None, GROUPS[resource] != "mnesia"))
    groups = {GROUPS[r] for r in resources if GROUPS[r]}
    within = scope.inside(
        resources=allowed(scope.resources, scope, groups), open=scope.open | groups, innermost=groups or scope.innermost
    )
    ops = body(within, 1, 4)
    if chance(0.25):
        ops.insert(random.randint(max(0, len(ops) - 1), len(ops)), ending(within))
    op = {"op": "transact", "rs": resources, "body": ops}
    if chance(0.1):
        op["api"] = "data_layer"
        op["opts"] = {"rollback": chance(0.5)}
    elif chance(0.15):
        op["opts"] = {"return_notifications?": True}
    return op


def operation(scope):
    choice = random.random()
    resource = random.choice(scope.resources)
    if scope.depth < 3 and choice < (0.3 if scope.depth == 0 else 0.1):
        return transact(scope)
    if scope.reads_only:
        return single(resource, True)
    if scope.depth < 3 and choice < (0.5 if scope.depth == 0 else 0.25):
        return act(resource, scope)
    if scope.depth < 3 and choice < (0.6 if scope.depth == 0 else 0.3):
        within = scope.inside(raises=True)
        ops = body(within, 1, 2)
        if chance(0.4):
            ops.append({"op": "raise"} if chance(0.7) else ending(within))
        return {"op": "try", "body": ops}
    if chance(0.05):
        return {"op": "pause"}
    if chance(0.02) and GROUPS[resource] != "mnesia":
        return {"op": "stop", "r": resource}
    op = single(resource, scope.reads_only)
    if scope.depth > 0 and op["op"] in WRITES and chance(0.15) and not scope.reads_only:
        op["must"] = True
    return op


def single(resource, reads_only=False):
    kind = random.choice(["read", "get"]) if reads_only else random.choice(
        ["read", "read", "get", "create", "create", "update", "update", "update", "update", "upsert", "destroy", "destroy"]
        + ["bulk_create", "bulk_update", "bulk_destroy"]
    )
    if kind == "get" and GROUPS[resource] == "mnesia":
        kind = "read"
    op = {"op": kind, "r": resource}
    if kind == "read":
        if chance(0.3):
            op["ids"] = ids()
        if chance(0.2):
            op["action"] = "tx"
    elif kind == "get":
        op["id"] = ident()
    elif kind == "create":
        op["input"] = values(True)
    elif kind == "upsert":
        op["op"] = "create"
        op["input"] = values(True)
        op["opts"] = {"upsert?": True}
        if chance(0.6):
            op["input"]["name"] = random.choice(["a", "b", "c", "d"])
            op["opts"]["upsert_identity"] = "by_name"
        op["opts"]["upsert_fields"] = random.choice([["n"], ["n", "name"], ["ref"]])
    elif kind == "update":
        op["id"] = ident()
        action = random.choice(["update", "slow_update", "bump", "slow_bump", "versioned", "slow_versioned"])
        if chance(0.03):
            action = "locked_bump"
        # The original ignores atomics in Mnesia
        if GROUPS[resource] == "mnesia" and action.endswith("bump"):
            action = "slow_update"
        op["action"] = action
        op["input"] = {"by": random.randint(1, 3)} if action.endswith("bump") else values()
    elif kind == "destroy":
        op["id"] = ident()
    elif kind == "bulk_create":
        # A record that is written twice is returned as it is at the end by the original
        keys, names = random.sample([1, 2, 3, 4, 5, 6, 7], 3), random.sample(["a", "b", "c", "d", "e"], 3)
        op["inputs"] = []
        for key in keys[: random.randint(1, 3)]:
            fields = dict(values(), id=key)
            if fields.get("name"):
                fields["name"] = names.pop()
            op["inputs"].append(fields)
        op["opts"] = bulk_options(resource)
        if chance(0.3):
            names = random.sample(["a", "b", "c", "d"], 3)
            for fields in op["inputs"]:
                fields["name"] = names.pop()
            op["opts"].update({"upsert?": True, "upsert_identity": "by_name", "upsert_fields": ["n"]})
            # What it writes before an error stays in the original
            op["opts"]["transaction"] = "batch"
            if not GROUPS[resource]:
                del op["inputs"][1:]
    elif kind in ("bulk_update", "bulk_destroy"):
        if chance(0.7):
            op["ids"] = ids()
        op["opts"] = bulk_options(resource)
        op["opts"]["strategy"] = random.choice([["atomic"], ["atomic_batches"], ["stream"], ["atomic", "stream"]])
        if op["opts"]["strategy"] == ["atomic"]:
            op["opts"].pop("batch_size", None)
        if kind == "bulk_update":
            op["action"] = random.choice(["update", "bump"])
            op["input"] = {"by": 1} if op["action"] == "bump" else {"n": random.randint(0, 9)}
        if resource in ("Vault", "Item") or "stream" in op["opts"]["strategy"]:
            op["opts"]["strategy"] = ["stream"]
            if kind == "bulk_update":
                op["action"] = random.choice(["slow_update", "slow_bump"])
                if GROUPS[resource] == "mnesia":
                    op["action"] = "slow_update"
                op["input"] = {"by": 1} if op["action"] == "slow_bump" else {"n": random.randint(0, 9)}
    return op


def seeds(resources):
    records = []
    for resource in sorted(set(resources)):
        names = random.sample(["a", "b", "c", "d"], 4)
        for key in sorted(random.sample([1, 2, 3, 4], random.randint(1, 4))):
            name = names.pop() if chance(0.8) else None
            records.append([resource, key, name, random.randint(0, 9), random.randint(1, 3), None])
    return records


def schedule(kind, number):
    count = random.choice([2, 2, 2, 3, 3, 4])
    scope = Scope(random.sample(KINDS[kind], 3) if chance(0.6) else KINDS[kind])
    if not any(GROUPS[resource] for resource in scope.resources):
        scope.resources.append("Account" if kind != "mnesia" else "Vault")
    workers = [body(scope, 1, 3) for _ in range(count)]
    order = [random.randrange(count) for _ in range(random.randint(4, 40))]
    if chance(0.3):
        # In turns
        order = list(range(count)) * 10
    return {"id": number, "seed": seeds(scope.resources), "workers": workers, "order": order}


SLEEP, SHORT, NESTED, LONG = 150, 50, 100, 5000


def timeouts(number):
    """A single worker whose operations take longer than they may. What a timeout leaves behind goes on for a
    while, so that there is a pause after each operation."""
    resources = random.choice([["Account", "Entry", "Plain"], ["Plain"], ["Plain", "Account"], ["Account", "Stock"], ["Vault", "Plain"]])
    scope = Scope(resources, kills=False)
    ops = []
    for _ in range(random.randint(1, 2)):
        op = timed(scope, 0)
        ops += [op, {"op": "sleep", "ms": SLEEP + json.dumps(op).count("sleep") * 2 * SLEEP}]
    return {"id": number, "free": True, "seed": seeds(scope.resources), "workers": [ops], "order": []}


def timed(scope, depth):
    # See `transact`
    usable = [name for name in scope.resources if GROUPS[name] not in scope.open - scope.innermost]
    resource = random.choice(usable or ["Plain"])
    # Two that end at the same time would race
    short = NESTED if depth else SHORT
    limit = random.choice([short, short, short, LONG, None])
    if scope.open and GROUPS[resource] not in scope.open:
        # The original leaves the transactions of other resources, and then waits for itself
        limit = None
    grouped = [name for name in usable if GROUPS[name]]
    if chance(0.2) and grouped:
        resource = random.choice(grouped)
        within = scope.inside(open=scope.open | {GROUPS[resource]}, innermost={GROUPS[resource]})
        op = {"op": "transact", "rs": [resource], "body": slow_body(within, depth)}
        if GROUPS[resource] in scope.open:
            limit = None
    else:
        op = act(resource, scope.inside(depth=3))
        while op["op"].startswith("bulk") and GROUPS[resource] == "mnesia":
            op = act(resource, scope.inside(depth=3))
        group = GROUPS[resource]
        opened = {group} if group and op["action"] not in ("act_run", "act_read") else set()
        if op["action"] == "act_touching" and group:
            opened.add("shop")
        for hook, found in op["hooks"].items():
            around = "transaction" in hook
            within = scope if around else scope.inside(open=scope.open | opened, innermost=opened or scope.innermost)
            # The original forgets the notifications of these, and commits what failed reads have written
            within = within.inside(reads_only=op["op"] == "run" and around or op["op"] == "read" and chance(0.5))
            fails = op["op"] != "read" or op["action"] != "act_read_tx" and within.reads_only
            if hook == "run":
                op["hooks"][hook] = slow_body(within, depth, fails)
            elif hook.startswith("around"):
                op["hooks"][hook] = [{"before": slow_body(within, depth, fails), "after": slow_body(within, depth, fails)}]
            else:
                op["hooks"][hook] = [slow_body(within, depth, fails)]
        if op["op"] == "run":
            return op
        if op["op"] == "read" and chance(0.2) and limit and not depth:
            op["action"] = "act_read_hasty"
    if limit:
        op.setdefault("opts", {})["timeout"] = limit
    elif op["op"] != "transact" and chance(0.4) and not scope.open and not depth:
        op.setdefault("opts", {})["domain"] = "Hasty"
    if op["op"] == "destroy" and chance(0.3) and not scope.open:
        op["changeset_timeout"] = random.choice([short, LONG])
    return op


def slow_body(scope, depth, fails=True):
    ops = []
    if chance(0.5):
        ops.append({"op": "sleep", "ms": SLEEP})
    if chance(0.4) and not scope.reads_only:
        ops.append({"op": "create", "r": random.choice(scope.resources), "input": {"id": random.randint(5, 9)}})
    if depth < 1 and chance(0.2) and not scope.reads_only:
        ops.append(timed(scope, depth + 1))
    if chance(0.1) and fails:
        ops.append({"op": "fail"})
    return ops + [{"op": "log", "text": "here"}]


HOOKS = ["before_transaction", "around_transaction", "before_action", "after_action", "after_transaction"]


def many_hooks(number):
    """A single worker whose actions have several hooks of each kind, which fail, replace results or errors, and
    run other actions."""
    resources = random.choice([["Account", "Entry"], ["Plain"], ["Stock"], ["Vault"], ["Vault", "Item"]])
    scope = Scope(resources, kills=False)
    ops = [hooked(scope, 0) for _ in range(random.randint(1, 2))]
    return {"id": number, "free": True, "seed": seeds(scope.resources), "workers": [ops], "order": []}


def hooked(scope, depth):
    resource = random.choice(scope.resources)
    group = GROUPS[resource]
    kind = random.choice(["create", "update", "destroy", "read", "read", "read", "run", "run"])
    action = "act_" + kind
    if kind in ("read", "run") and group and chance(0.5):
        action += "_tx"
    op = {"op": kind, "r": resource, "action": action, "hooks": {}}
    if kind in ("update", "destroy"):
        op["id"] = ident()
    if kind in ("create", "update"):
        op["input"] = values(kind == "create")
    if kind == "read" and chance(0.3):
        op["ids"] = ids()
    names = list(HOOKS)
    if kind in ("create", "update", "destroy"):
        names.append("around_action")
    if kind == "read":
        names.append("authorize_results")
    if group == "mnesia" and kind in ("update", "destroy"):
        # See `hooks`
        names = [name for name in names if name not in ("before_transaction", "around_transaction")]
    fails = chance(0.5)
    # The original commits what a read has written before it fails
    if action == "act_read_tx" and depth == 2:
        fails = False
    writes = depth < 2 and not (fails and action == "act_read_tx")
    text = 0
    for hook in random.sample(names, random.randint(1, len(names))):
        found = []
        for _ in range(random.choice([1, 1, 2, 3])):
            text += 1
            ops = [{"op": "log", "text": f"{hook} {text}"}]
            # The original forgets the notifications of these
            forgets = action == "act_run_tx" and "transaction" in hook
            if chance(0.15) and writes and not forgets:
                ops.append(hooked(scope, depth + 1) if chance(0.4) else {"op": "create", "r": resource, "input": {"id": random.randint(5, 9)}})
            if chance(0.15) and hook in ("before_action", "after_action") and (writes or depth == 2):
                ops.append({"op": "notify"})
            if chance(0.15) and hook == "before_action" and kind != "run":
                ops.append({"op": "set_result", "error": chance(0.3) and fails})
            if chance(0.2) and fails:
                ops.append({"op": "fail", "text": f"{hook} {text}"})
            # The original crashes when a hook of a read does this
            if chance(0.3) and hook == "after_transaction" and kind != "read":
                ops.append({"op": "rescue"})
            if hook.startswith("around"):
                at = random.randint(0, len(ops))
                ops = {"before": ops[:at], "after": ops[at:]}
            found.append(ops)
        op["hooks"][hook] = found
    if kind == "run":
        op["hooks"]["run"] = [{"op": "log", "text": "run"}]
        if chance(0.2):
            op["hooks"]["run"].append({"op": "notify"})
        if chance(0.2) and fails:
            op["hooks"]["run"].append({"op": "fail", "text": "run"})
    return op


def main():
    kind, count, seed = sys.argv[1], int(sys.argv[2]), sys.argv[3]
    random.seed(f"{kind} {seed}")
    for number in range(1, count + 1):
        if kind == "timeouts":
            scenario = timeouts(number)
        elif kind == "hooks":
            scenario = many_hooks(number)
        else:
            scenario = schedule(kind, number)
        print(json.dumps(scenario))


main()
