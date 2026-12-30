#!/usr/bin/env python3
"""Makes random stories: `generate.py KIND COUNT SEED > stories.jsonl`. The same seed gives the same stories."""

import json
import random
import sys

R = random.Random()


def chance(percent):
    return R.random() * 100 < percent


def pick(*items):
    return R.choice(items[0] if len(items) == 1 else items)


def weighted(*pairs):
    """`(weight, value or function)`"""
    found = R.choices([value for _, value in pairs], [weight for weight, _ in pairs])[0]
    return found() if callable(found) else found


def some(items, least, most):
    items = list(items)
    return R.sample(items, min(len(items), R.randint(least, most)))


def a(name):
    return {"a": name}


def dt(text):
    return {"dt": text if "T" in text else text + "T00:00:00Z"}


def m(fields, strings=False):
    return {"m": [[key if strings else a(key), value] for key, value in fields.items()]}


def ref(name, *path):
    return ["ref", list(path), name]


def v(value):
    return ["v", value]


def op(name, left, right):
    return ["op", name, left, right]


def call(name, *args, **named):
    return ["call", [], name, list(args), [[key, value] for key, value in named.items()]]


class Schema:
    """What can be read of a resource: `{name: type}`, and `{name: (resource, many?)}` of relationships."""

    def __init__(self, attributes, computed, related, args=None):
        self.attributes, self.fields = list(attributes), attributes | computed
        self.related, self.args = related, args or {}


class Reads:
    """Random queries for the resources of a world."""

    def __init__(self, schemas, values, times=False):
        self.schemas, self.values, self.times = schemas, values, times

    def value(self, type_):
        return None if chance(4) else self.values(type_)

    def field(self, resource, depth=1):
        schema = self.schemas[resource]
        ones = [name for name, (_, many) in schema.related.items() if not many]
        if depth and ones and chance(20):
            name = pick(ones)
            _, field, type_ = self.field(schema.related[name][0], 0)
            # Calculations without fields have a value there even when nothing is related
            if field not in ("now", "today", "soon"):
                return [name], field, type_
        field = pick([name for name, type_ in schema.fields.items() if type_ not in ("list", "map")])
        return [], field, schema.fields[field]

    def relative_time(self):
        unit = a(pick("day", "week", "month", "hour"))
        size = pick(0, 1, 2, 30, 45, 365)
        return weighted((4, lambda: call("now")), (3, lambda: call("ago", v(size), v(unit))),
                        (3, lambda: call("from_now", v(size), v(unit))))

    def comparison(self, resource):
        path, field, type_ = self.field(resource)
        left = ref(field, *path)
        operator = pick("==", "!=", "<", ">", "<=", ">=") if type_ not in ("bool",) else pick("==", "!=")
        if self.times and type_ == "time" and chance(60):
            return op(operator, left, self.relative_time())
        if self.times and type_ == "date" and chance(50):
            return op(operator, left, call("today"))
        if chance(10):
            return call("is_nil", left)
        if chance(12) and type_ != "bool":
            return op("in", left, v([self.values(type_) for _ in range(R.randint(0, 3))]))
        # The original drops `id != nil` when there is another condition for the id
        value = self.values(type_) if operator == "!=" and field.endswith("id") else self.value(type_)
        return op(operator, left, v(value))

    def condition(self, resource, depth=2):
        many = [name for name, (_, many) in self.schemas[resource].related.items()]
        choices = [(60, lambda: self.comparison(resource))]
        if depth:
            choices += [
                (12, lambda: ["and", self.condition(resource, depth - 1), self.condition(resource, depth - 1)]),
                (10, lambda: ["or", self.condition(resource, depth - 1), self.condition(resource, depth - 1)]),
                (6, lambda: ["not", self.condition(resource, depth - 1)]),
            ]
            if many:
                choices.append((14, lambda: self.exists(resource, pick(many), depth)))
        return weighted(*choices)

    def exists(self, resource, name, depth):
        return ["exists", [], [name], self.condition(self.schemas[resource].related[name][0], depth - 1)]

    def sort(self, resource):
        fields = [name for name, type_ in self.schemas[resource].fields.items() if type_ not in ("list", "map")]
        orders = [None, "asc", "desc", "asc_nils_first", "desc_nils_last"]
        return [[name, pick(orders)] for name in some(fields, 1, 2)] + [["id", None]]

    def load(self, resource, depth=2):
        schema = self.schemas[resource]
        items = some(schema.fields, 0, 3)
        for name, type_ in schema.args.items():
            if chance(15):
                items.append([name, {"args": m({key: self.values(kind) for key, kind in type_.items()})}])
        for name in some(schema.related, 0, 2) if depth else []:
            target = schema.related[name][0]
            items.append(weighted(
                (3, name),
                (3, lambda: [name, {"load": self.load(target, depth - 1)}]),
                (3, lambda: [name, {"q": self.query(target, depth - 1, tenant=False)}]),
            ))
        return items

    def aggregate(self, resource):
        name = pick(list(self.schemas[resource].related))
        kind = pick("count", "exists", "list", "sum", "max", "first")
        opts, target = {}, self.schemas[resource].related[name][0]
        numbers = [field for field, type_ in self.schemas[target].fields.items() if type_ == "int"]
        if kind not in ("count", "exists"):
            opts["field"] = pick(numbers)
        query = {}
        if chance(50):
            query["filter"] = {"e": self.condition(target, 1)}
        if kind in ("list", "first"):
            query["sort"] = self.sort(target)
        if query:
            opts["query"] = query
        return kind, [name], opts

    def query(self, resource, depth=2, tenant=True):
        ops = []
        if chance(55):
            ops.append(["filter", {"e": self.condition(resource)}])
        if chance(35):
            ops.append(["sort", self.sort(resource)])
        if chance(15):
            ops.append(["limit", R.randint(0, 3)])
        if chance(8):
            ops.append(["offset", R.randint(0, 2)])
        if depth and chance(60):
            ops.append(["load", self.load(resource, depth - 1)])
        if self.schemas[resource].related and chance(12):
            kind, path, opts = self.aggregate(resource)
            ops.append(["aggregate", "extra", kind, path, opts])
        if chance(10):
            ops.append(["calculate", "own", "boolean", self.condition(resource, 1)])
        if chance(6):
            ops.append(["select", some(self.schemas[resource].attributes, 1, 2)])
        return {"r": resource, "ops": ops}


# ------------------------------------------------------------------------------------ Temporal resources


class Temporal:
    NAMES = ["Ada", "Bob", "Cid", "x", "keep"]
    # Writes happen in the middle of months, since the table is read at their start
    TIMES = [f"{y}-{mo:02}-15" for y in (2020, 2021) for mo in range(1, 13)]
    DATES = TIMES[:20:3]

    def __init__(self):
        self.reads = Reads({
            "Plan": Schema(dict(id="int", name="str", price="int", grace="int", launched_at="time", day="date"),
                           dict(now="time", today="date", launched="bool", is_new="bool", grace_start="time", soon="time",
                                days_left="bool", label="str", seat_price="int", sub_count="int", total_seats="int",
                                sub_codes="list", first_owner="str", note_count="int", old_note_count="int",
                                has_subs="bool", last_note_at="time"), {"subs": ("Sub", True), "notes": ("Note", True), "recent_notes": ("Note", True),
                                  "owners": ("Owner", True), "top_sub": ("Sub", False)}, {"in_days": {"days": "days"}}),
            "Sub": Schema(dict(id="int", seats="int", code="str", plan_id="int", owner_id="int"),
                          dict(plan_name="str", cost="int", label_count="int", label_names="list", plan_label="str"), {"plan": ("Plan", False), "owner": ("Owner", False), "labels": ("Label", True)}),
            "Owner": Schema(dict(id="int", name="str", joined_at="time"),
                            dict(is_member="bool", sub_count="int", seats="int"), {"subs": ("Sub", True)}),
            "Note": Schema(dict(id="int", body="str", at="time", plan_id="int"), dict(plan_name="str"),
                           {"plan": ("Plan", False)}),
            "Label": Schema(dict(id="int", name="str"), {}, {}),
        }, self.value, times=True)

    def value(self, type_):
        if type_ == "int":
            return pick(0, 1, 1, 2, 2, 3, 4, 5, 10, 30)
        if type_ == "days":
            return pick(-3, 0, 1, 40)
        if type_ == "str":
            return pick(self.NAMES + ["c1", "c2", "Ada!"])
        if type_ == "time":
            return dt(pick(self.TIMES))
        if type_ == "date":
            return {"date": pick(self.TIMES)}
        return chance(50)

    def instant(self):
        return weighted((85, lambda: dt(pick(self.TIMES))), (5, dt("2020-06-15T12:30:45.123456Z")),
                        (3, dt("2090-01-15")), (2, dt("2020-06-15T12:30:45Z")), (2, dt("1980-01-15")))

    def range(self):
        lower, upper = sorted([self.instant(), self.instant()], key=lambda time: time["dt"])
        if chance(12):
            lower = None
        if chance(15):
            upper = None
        if chance(4):
            lower, upper = upper, lower
        if chance(3):
            upper = lower
        return {"range": [lower, upper, weighted((80, "[)"), (8, "[]"), (6, "()"), (6, "(]"))]}

    def write_time(self, now=True):
        """The `as_of` of a write. `None` stands for no option."""
        return weighted(
            (55, self.instant), (28, self.range), (10 if now else 0, None), (4 if now else 0, a("now")),
            (1, {"range": [self.instant(), a("now"), "[)"]} if now else self.instant), (0.5, {"date": "2020-02-15"}), (0.5, 5),
            (0.5, "2020-02-15T00:00:00Z"), (0.5, {"range": [{"date": "2020-02-15"}, None, "[)"]}))

    def read_time(self):
        return weighted((80, self.instant), (10, None), (6, a("now")), (1, self.range), (1, {"date": "2020-02-15"}),
                        (1, "2020-02-15"))

    def plan(self, id_=None):
        fields = {"id": id_ or R.randint(1, 3), "name": pick(self.NAMES)}
        if chance(50):
            fields["price"] = pick(1, 5, 10, 999)
        if chance(40):
            fields["grace"] = pick(0, 1, 10, 45, -5)
        if chance(60):
            fields["launched_at"] = dt(pick(self.TIMES))
        if chance(30):
            fields["day"] = {"date": pick(self.TIMES)}
        return fields

    def sub(self, id_=None):
        return {"id": id_ or R.randint(1, 4), "seats": pick(1, 2, 3, 5), "code": pick("c1", "c2", "c3", "c4", None),
                "plan_id": pick(1, 2, 3, None), "owner_id": pick(1, 2, None)}

    def gated(self):
        return {"id": R.randint(1, 3), "name": pick(self.NAMES), "opens_at": dt(pick(self.TIMES)),
                "owner_id": pick(1, 2, None)}

    def seed(self):
        seeds = []

        def put(resource, fields, time=None):
            seeds.append({"op": "seed", "r": resource, "input": m(fields), "opts": {"as_of": time} if time else {}})

        def versions(resource, make, period):
            # Consecutive periods, sometimes with gaps
            times = sorted(some(self.TIMES[:18], 1, 3))
            for index, start in enumerate(times):
                last = index + 1 == len(times)
                end = None if last and chance(75) else (self.TIMES[self.TIMES.index(start) + 1] if chance(20) else (
                    times[index + 1] if not last else self.TIMES[19]))
                put(resource, make() | {period: {"range": [dt(start), end and dt(end), "[)"]}})

        for id_ in some([1, 2, 3], 1, 3):
            versions("Plan", lambda: self.plan(id_), "valid_at")
        for id_ in some([1, 2, 3, 4], 1, 4):
            versions("Sub", lambda: self.sub(id_) | {"code": f"c{id_}"}, "period")
        for id_ in some([1, 2, 3], 0, 3):
            versions("Label", lambda: {"id": id_, "name": pick(self.NAMES)}, "valid_at")
        for sub in some([1, 2, 3], 0, 2):
            versions("SubLabel", lambda: {"sub_id": sub, "label_id": pick(1, 2, 3)}, "valid_at")
        for id_ in [1, 2]:
            put("Owner", {"id": id_, "name": pick(self.NAMES), "joined_at": dt(pick(self.TIMES))})
        for id_ in some(range(1, 6), 0, 4):
            put("Note", {"id": id_, "body": pick(self.NAMES), "at": dt(pick(self.TIMES)), "plan_id": pick(1, 2, 3, None)})
        for _ in range(R.randint(0, 2)):
            versions("Gated", lambda id_=len(seeds): self.gated() | {"id": id_}, "valid_at")
        return seeds

    # Several writes at once in the same second are only distinct for periods with microseconds
    SUB_ACTIONS = {"create_subs", "manage_subs", "cascade_seats", "cascade", "cascade_first", "label"}

    def write(self, state):
        resource = weighted((50, "Plan"), (30, "Sub"), (8, "Label"), (5, "SubLabel"), (7, "Gated"), (6, "Owner"), (4, "Note"))
        create = weighted((6, "create"), (2, "bulk_create"))
        kind = weighted((30, create), (38, "update"), (14, "destroy"), (12, "bulk_update"), (6, "bulk_destroy"), (4, "update_many"))
        if resource == "SubLabel" and "update" in kind:
            kind = create
        type_ = "update" if "update" in kind else kind.replace("bulk_", "")
        action = self.action(resource, type_)
        now = resource == "Plan" and action not in self.SUB_ACTIONS or resource in ("Label", "SubLabel", "Gated", "Owner", "Note")
        if not now and chance(10) and not state.get("now"):
            now = state["now"] = True
            time = pick(None, a("now"))
        else:
            time = self.write_time(now)
        story = {"op": kind, "r": resource, "a": action, "opts": {}}
        if time is not None:
            if kind in ("create", "update", "destroy") and chance(15):
                # After the changeset was built, or when it runs
                story["as_of" if chance(50) else "late"] = time if "as_of" in story else None
                if chance(50):
                    story["as_of"] = time
                    story.pop("late", None)
                else:
                    story.pop("as_of", None)
                    story["late"], story["opts"]["as_of"] = ["as_of"], time
            else:
                story["opts"]["as_of"] = time
        if resource == "Gated":
            if chance(60):
                story["opts"]["actor"] = m({"id": pick(1, 2, 3)})
            if chance(25):
                story["opts"]["authorize?"] = False
        make = lambda: self.input(resource, action)
        if kind == "bulk_create":
            story["inputs"] = [m(make()) for _ in range(R.randint(1, 4))]
        elif kind == "update_many":
            story["inputs"] = [[self.target(resource), m(make())] for _ in range(R.randint(1, 3))]
        else:
            story["input"] = m(make(), strings=chance(5))
        if kind.startswith("bulk_") or kind == "update_many":
            story["opts"] |= {"return_records?": True, "return_errors?": True, "sorted?": True}
            if chance(30) and kind != "bulk_create":
                story["opts"]["strategy"] = weighted((3, ["atomic"]), (3, ["stream"]), (2, ["atomic_batches"]),
                                                     (3, ["atomic", "atomic_batches", "stream"]))
            elif kind != "bulk_create":
                story["opts"]["strategy"] = ["atomic", "atomic_batches", "stream"]
            if chance(10):
                story["opts"]["transaction"] = pick("all", "batch", "false")
            if chance(15):
                story["opts"]["stop_on_error?"] = True
            if kind in ("bulk_update", "bulk_destroy"):
                if chance(40):
                    story["recs"] = [self.target(resource) for _ in range(R.randint(1, 3))]
                else:
                    query = {"r": resource, "ops": []}
                    if resource in self.reads.schemas and chance(70):
                        query["ops"].append(["filter", {"e": self.reads.condition(resource, 1)}])
                    if resource != "SubLabel" and chance(25):
                        query["ops"].append(["sort", [["id", None]]])
                        # Versions have no order in the original, so any of them can be the first
                        if chance(50) and "range" not in str(time):
                            query["ops"].append(["limit", R.randint(1, 2)])
                    if chance(15):
                        query["ops"].append(["as_of", self.instant()])
                    story["q"] = query
        elif type_ != "create":
            story["rec"] = self.target(resource)
        if kind in ("create", "update") and "late" not in story and "as_of" not in story and chance(20):
            story["via"] = "input"
        if kind == "destroy" and chance(50):
            story["opts"]["return_destroyed?"] = True
        if kind in ("create", "update") and resource in ("Plan", "Sub") and chance(12):
            # Queries are shown in another way when they are refused
            story["opts"]["load"] = self.reads.load(resource, 0 if "range" in json.dumps(story) else 1)
        if kind == "create" and resource == "Plan" and action in ("create", "upsert") and chance(10):
            story["opts"] |= {"upsert?": True, "upsert_fields": pick([["name"], ["price", "name"], []])}
        return story

    def action(self, resource, type_):
        if resource == "Plan":
            if type_ == "create":
                return weighted((45, "create"), (5, "create_stamped"), (8, "create_subs"),
                                (5, "create_past"), (2, "create_unsafe"), (2, "create_safe"),
                                (2, "create_unsafe_validation"), (2, "create_safe_validation"),
                                (2, "create_unsafe_hook"), (12, "upsert"), (12, "upsert_all"))
            if type_ == "update":
                return weighted((25, "update"), (15, "update_loose"), (12, "raise_price"), (5, "launch"),
                                (5, "launch_now"), (5, "update_new"), (5, "update_launched"), (8, "manage_subs"),
                                (6, "update_and_load"), (2, "update_unsafe"), (2, "update_unsafe_loose"),
                                (8, "cascade_seats"))
            return weighted((40, "destroy"), (12, "destroy_loose"), (8, "destroy_new"), (10, "cancel"), (12, "cascade"),
                            (8, "cascade_first"))
        if resource == "Sub":
            return {"create": lambda: weighted((6, "create"), (3, "upsert_code")),
                    "update": lambda: weighted((6, "update"), (3, "add_seats"), (2, "label")),
                    "destroy": lambda: "destroy"}[type_]()
        if resource == "Owner":
            return {"create": pick("create", "create_stamped"), "update": pick("update", "stamp"), "destroy": "destroy"}[type_]
        if resource == "Gated" and type_ == "update":
            return pick("update", "late")
        return type_

    def input(self, resource, action):
        if resource == "Plan":
            fields = self.plan()
            allowed = {"create": fields.keys(), "update": fields.keys() - {"id"}, "create_past": {"id", "name", "launched_at"},
                       "upsert": {"id", "name", "price"}, "upsert_all": {"id", "name", "price"},
                       "update_loose": {"name", "price"}, "raise_price": set(), "launch": set(), "launch_now": set(),
                       "create_subs": {"id", "name"}, "manage_subs": {"name"}, "cascade_seats": {"name"}}
            names = allowed.get(action, {"id", "name"} if "create" in action else {"name"})
            if action in ("destroy", "destroy_loose", "destroy_new", "cancel", "cascade", "cascade_first"):
                names = set()
            fields = {name: value for name, value in fields.items() if name in names}
            if action in ("create_subs", "manage_subs"):
                subs = [{key: value for key, value in self.sub().items() if key in ("id", "seats", "code")} for _ in range(R.randint(0, 3))]
                fields["subs"] = [m(sub, strings=True) for sub in subs]
            if action == "cascade_seats":
                fields["seats"] = pick(7, 8, -1)
            if action == "raise_price":
                fields["by"] = pick(1, 2, 3, 990)
            return fields
        if resource == "Sub":
            if action == "label":
                return {"labels": some([1, 2, 3], 0, 3)}
            if action in ("destroy", "add_seats"):
                return {}
            fields = self.sub()
            if action == "upsert_code":
                del fields["owner_id"]
            if action == "update":
                del fields["id"]
                fields = {name: fields[name] for name in some(fields, 1, 3)}
            return fields
        if "destroy" in action or action == "stamp":
            return {}
        if resource == "SubLabel":
            return {"sub_id": R.randint(1, 4), "label_id": R.randint(1, 3)}
        if resource == "Gated":
            fields = self.gated()
            return {"name": fields["name"]} if action in ("update", "late") else fields
        fields = {"id": R.randint(1, 5), "name": pick(self.NAMES)}
        if resource == "Owner" and "stamp" not in action:
            fields["joined_at"] = dt(pick(self.TIMES))
        if resource == "Note":
            fields = {"id": R.randint(1, 6), "body": pick(self.NAMES), "at": dt(pick(self.TIMES)), "plan_id": pick(1, 2, 3, None)}
        if action == "update":
            del fields["id"]
        return fields

    def target(self, resource):
        """A record, as it was at some time."""
        id_ = m({"sub_id": R.randint(1, 3), "label_id": R.randint(1, 3)}) if resource == "SubLabel" else R.randint(1, 3)
        opts = {} if chance(35) or resource in ("Owner", "Note") else {"as_of": dt(pick(self.TIMES[4:]))}
        return {"r": resource, "id": id_, "opts": opts}

    def read(self, _):
        resource = weighted((50, "Plan"), (25, "Sub"), (10, "Owner"), (10, "Note"), (5, "Label"), (12, "Gated"))
        opts, query = {}, None
        time = self.read_time()
        if resource == "Gated":
            query = {"r": resource, "ops": []}
            opts["actor"] = m({"id": pick(1, 2, 3)}) if chance(70) else None
        else:
            query = self.reads.query(resource)
        if resource in ("Plan", "Owner") and chance(20):
            action = pick("launched", "since", "seen", "unsafe_prepare") if resource == "Plan" else pick("members", "unsafe_prepare")
            query |= {"a": action, "args": m({"days": pick(0, 20, 60)} if action == "since" else {})}
        if time is not None:
            if chance(30):
                # What was added to a query before is not always about the time in the original
                query["ops"].insert(0, ["as_of", time])
            elif "a" in query and chance(40):
                query["opts"] = {"as_of": time}
            else:
                opts["as_of"] = time
        if resource == "Plan" and "a" not in query and chance(12):
            opts["page"] = {"k": [["limit", R.randint(1, 2)]] + ([["count", True]] if chance(40) else []) +
                            ([["offset", R.randint(0, 1)]] if chance(40) else [])}
            query["ops"] = [step for step in query["ops"] if step[0] not in ("limit", "offset")]
            self.sort_by_values(query)
            return {"op": "read", "q": query, "opts": opts, "pages": pick(["next"], ["next", "prev"])}
        kind = weighted((60, "read"), (4, "stream"), (4, "count"), (4, "exists"), (5, "sum"), (5, "list"), (4, "first"),
                        (6, "aggregate"), (6, "calculate"))
        if resource == "Gated" or resource == "Label":
            kind = pick("read", "count")
        if kind == "calculate" and resource != "Note":
            if resource != "Plan":
                kind = "read"
            else:
                opts = {"as_of": time} if time is not None else {}
                name = pick("now", "today", "soon", "label", "launched", "is_new", "seen_as_of", "grace_start", "in_days")
                if name == "in_days":
                    opts["args"] = m({"days": 3})
                request = {"op": "calculate", "r": "Plan", "calculation": name, "opts": opts}
                if chance(60):
                    request["id"] = R.randint(1, 3)
                else:
                    opts["refs"] = m({"name": "x", "launched_at": self.value("time"), "grace": 3})
                return request
        elif kind == "calculate":
            kind = "read"
        numbers = {"Plan": "price", "Sub": "seats", "Owner": "id", "Note": "id"}
        request = {"op": kind, "q": query, "opts": opts}
        if kind == "stream":
            self.sort_by_values(query)
        if kind in ("sum", "list", "first"):
            request["field"] = numbers[resource]
        if kind != "read" and kind != "stream":
            query["ops"] = [step for step in query["ops"] if step[0] not in ("load", "aggregate", "calculate", "select")]
        if kind == "aggregate":
            request["aggregates"] = [["n", "count", {}], ["m", "count", {"query": {"filter": {"e": self.reads.condition(resource, 1)}}}]]
        return request

    def sort_by_values(self, query):
        """Leaves out sorts by calculations without fields, whose value is not in the keysets of the original."""
        by_time = lambda step: step[0] == "sort" and any(name in json.dumps(step) for name in ("now", "today", "soon"))
        query["ops"] = [step for step in query["ops"] if not by_time(step)]

    def other(self, _):
        kind = weighted((4, "build"), (3, "can"), (3, "again"), (2, "action"))
        if kind == "again":
            resource = pick("Plan", "Plan", "Sub", "Owner")
            request = {"op": kind, "rec": self.target(resource), "opts": {}}
            if chance(70):
                request["load"] = self.reads.load(resource, 2) or ["id"]
            if chance(35):
                request["opts"]["as_of"] = self.read_time() or a("now")
            return request
        if kind == "action":
            request = {"op": kind, "r": pick("Plan", "Owner"), "a": "reveal", "opts": {}}
            if request["r"] == "Plan" and chance(10):
                request["a"] = "reveal_unsafe"
        elif kind == "can":
            type_ = pick("read", "create", "update", "destroy", "action")
            action = {"update": pick("update", "late"), "action": "ping"}.get(type_, type_)
            request = {"op": kind, "r": "Gated", "a": action, "input": m(self.input("Gated", action) if type_ in ("create", "update") else {}),
                       "opts": {"actor": m({"id": pick(1, 2, 3)}) if chance(80) else None}}
            if type_ in ("update", "destroy"):
                request["rec"] = self.target("Gated")
            if type_ == "read" and chance(40):
                request["rec"] = self.target("Gated")
            if chance(30):
                request["subject"] = type_
            if chance(20):
                request["actor"] = self.target(pick("Plan", "Owner"))
                del request["opts"]["actor"]
            if chance(30):
                request["opts"]["maybe_is"] = pick(True, False)
        else:
            type_ = pick("create", "update", "destroy", "read", "action")
            resource = pick("Plan", "Owner") if type_ == "action" else pick("Plan", "Plan", "Sub", "Label", "Owner")
            action = "reveal" if type_ == "action" else type_
            request = {"op": kind, "subject": type_, "r": resource, "a": action, "opts": {},
                       "input": m(self.input(resource, type_) if type_ in ("create", "update") else {})}
            if type_ in ("update", "destroy"):
                request["rec"] = self.target(resource)
            if chance(50):
                request["then"] = [["as_of", self.write_time() or a("now")] for _ in range(R.randint(1, 2))]
        time = weighted((6, self.write_time), (3, self.instant), (2, None))
        if time is not None:
            if kind == "action" and chance(40):
                request["late"] = ["as_of"]
            request["opts"]["as_of"] = time
        return request

    def story(self):
        state = {}
        ops = [weighted((50, lambda: self.write(state)), (32, lambda: self.read(state)), (14, lambda: self.other(state)))
               for _ in range(R.randint(5, 11))]
        return {"world": pick("Temporal", "Temporal", "TemporalTx"), "seed": self.seed(), "ops": ops}


# ------------------------------------------------------------------------------------------- Tenants


class Tenants:
    NAMES = ["A", "B", "C", "E"]

    def __init__(self):
        self.reads = Reads({
            "Org": Schema(dict(id="int", name="str"), dict(shop_count="int"),
                          {"shops": ("Shop", True), "memos": ("Memo", True)}),
            "Shop": Schema(dict(id="int", name="str", size="int", org_id="int"),
                           dict(label="str", mine="bool", tenant="str", free="str", seen_free="str", seen_all="str",
                                item_count="int", any_item_count="int", item_price="int", item_names="list",
                                doc_count="int", doc_title="str", memo_count="int", tag_names="list", has_pages="bool",
                                same_name_count="int", all_item_count="int"),
                           {"org": ("Org", False), "items": ("Item", True), "docs": ("Doc", True), "memos": ("Memo", True),
                            "item_tags": ("Tag", True), "any_items": ("Item", True), "bypassed_items": ("Item", True),
                            "same_name": ("Shop", True), "tags": ("Tag", True)}),
            "Item": Schema(dict(id="int", name="str", price="int", owner="str", shop_id="int"),
                           dict(shop_name="str", seen_tenant="str", shop_label="str", tag_count="int"),
                           {"shop": ("Shop", False), "tags": ("Tag", True)}),
            "Doc": Schema(dict(id="int", title="str", shop_id="int"),
                          dict(shop_name="str", tenant="str", page_count="int", shop_label="str", memo_texts="list"),
                          {"shop": ("Shop", False), "pages": ("Page", True), "memos": ("Memo", True)}),
            "Page": Schema(dict(id="int", number="int", doc_id="int", memo_id="int"), dict(doc_title="str"),
                           {"doc": ("Doc", False), "memo": ("Memo", False)}),
            "Memo": Schema(dict(id="int", text="str", org_id="int", shop_id="int", doc_id="int"),
                           dict(shop_name="str", page_count="int", doc_title="str"),
                           {"org": ("Org", False), "shop": ("Shop", False), "doc": ("Doc", False), "pages": ("Page", True)}),
            "Tag": Schema(dict(id="int", name="str", org_id="int"), {}, {}),
        }, self.value)

    def value(self, type_):
        if type_ == "int":
            return pick(0, 1, 1, 2, 2, 3, 4, 10)
        if type_ == "str":
            return pick(self.NAMES + ["1", "o1", "A!"])
        return chance(50)

    def tenant(self):
        """`False` stands for no option."""
        return weighted((40, 1), (22, 2), (12, "t1"), (10, {"new": ["Org", m({"id": 1, "name": "one"})]}),
                        (4, {"new": ["Org", m({"id": 2, "name": "two"})]}), (12, False))

    def fields(self, resource, id_=None):
        fields = {"id": id_ or R.randint(1, 4)}
        shop, name = pick(1, 2, 3, None), pick(self.NAMES)
        fields |= {
            "Org": lambda: {"name": name},
            "Shop": lambda: {"name": name, "size": R.randint(1, 5)},
            "Item": lambda: {"name": pick("A", "B", "C", "D", "E"), "price": R.randint(1, 9), "shop_id": shop},
            "Doc": lambda: {"title": name, "shop_id": shop},
            "Page": lambda: {"number": R.randint(1, 9), "doc_id": pick(1, 2, None), "memo_id": pick(1, 2, None)},
            "Memo": lambda: {"text": name, "org_id": pick(1, 2, None), "shop_id": shop, "doc_id": pick(1, 2, None)},
            "Tag": lambda: {"name": name},
        }[resource]()
        return fields

    def seed(self):
        seeds = [{"op": "seed", "r": "Org", "input": m({"id": id_, "name": self.NAMES[id_]}), "opts": {}} for id_ in (1, 2)]

        def put(resource, fields, tenant=None):
            seeds.append({"op": "seed", "r": resource, "input": m(fields), "opts": {"tenant": tenant} if tenant else {}})

        for id_ in some(range(1, 5), 1, 4):
            put("Shop", self.fields("Shop", id_) | {"name": "ABCD"[id_ - 1], "org_id": pick(1, 1, 2)})
        for id_ in some(range(1, 7), 1, 6):
            put("Item", self.fields("Item", id_) | {"name": f"N{id_}", "owner": pick("o1", "o1", "o2", "ot1", None)})
        for tenant in (1, 2, "t1"):
            for id_ in some(range(1, 4), 0, 3):
                put("Doc", self.fields("Doc", id_) | {"title": pick(self.NAMES) + str(id_)}, tenant)
            for id_ in some(range(1, 4), 0, 3):
                put("Page", self.fields("Page", id_), tenant)
        if chance(40):
            put("Page", self.fields("Page", 1))
        for id_ in some(range(1, 5), 1, 4):
            put("Memo", self.fields("Memo", id_))
        for id_ in some(range(1, 4), 1, 3):
            put("Tag", self.fields("Tag", id_) | {"org_id": pick(1, 1, 2)})
        pairs = [(shop, tag) for shop in (1, 2, 3) for tag in (1, 2, 3)]
        for shop, tag in some(pairs, 0, 4):
            put("ShopTag", {"shop_id": shop, "tag_id": tag, "org_id": pick(1, 1, 2)})
        for item, tag in some(pairs, 0, 4):
            put("ItemTag", {"item_id": item, "tag_id": tag})
        return seeds

    ACTIONS = {
        "Shop": {"create": ["create"] * 5 + ["create_any", "create_bypass", "create_bypass_all", "upsert", "upsert", "upsert_name",
                                             "upsert_name", "create_items", "create_items", "create_bypass_items", "create_seen"],
                 "update": ["update"] * 5 + ["update_any", "update_any", "update_bypass", "update_bypass_all", "update_loose",
                                             "update_loose", "count_items", "update_items", "update_items", "cascade_size"],
                 "destroy": ["destroy"] * 4 + ["destroy_any", "destroy_bypass", "destroy_loose", "cascade", "cascade"],
                 "read": ["read", "any", "bypass", "bypass_all", "mine"]},
        "Item": {"create": ["create", "create", "upsert", "upsert_name"], "update": ["update", "update_loose", "update_bypass"],
                 "read": ["read", "any", "bypass", "bypass_all"]},
        "Doc": {"create": ["create", "create", "create_any", "upsert_title", "create_pages"],
                "update": ["update", "update", "update_any", "update_loose", "update_shop"],
                "destroy": ["destroy", "destroy_any", "cascade"], "read": ["read", "any", "bypass"]},
        "Memo": {"create": ["create", "create_shop"], "read": ["read", "with_shop"]},
    }

    def action(self, resource, type_):
        return pick(self.ACTIONS.get(resource, {}).get(type_, [type_]))

    def input(self, resource, action):
        nested = lambda name, keys, count=(0, 2): [
            m({key: value for key, value in self.fields(name).items() if key in keys}, strings=True) for _ in range(R.randint(*count))]
        if "destroy" in action or action in ("cascade", "count_items"):
            return {}
        fields = self.fields(resource)
        if action == "cascade_size":
            return {"size": 3, "price": R.randint(1, 9)}
        if resource == "Shop" and chance(25):
            fields["org_id"] = pick(1, 2, None)
        if resource == "Item" and chance(25):
            fields["owner"] = pick("o1", "o2", None)
        if action.startswith("update"):
            del fields["id"]
            fields = {name: fields[name] for name in some(fields, 1, 2)}
            if action == "update_bypass_all":
                fields.pop("size", None)
        if action == "create_seen":
            fields.pop("name")
        if action in ("create_items", "update_items", "create_bypass_items"):
            fields["items"] = nested("Item", ("id", "name", "price"))
            if action != "create_bypass_items":
                fields["docs"] = nested("Doc", ("id", "title"))
                fields["tags"] = some([1, 2, 3], 0, 2) if action == "update_items" else nested("Tag", ("id", "name"))
        if action == "create_pages":
            fields["pages"], fields["memos"] = nested("Page", ("id", "number")), nested("Memo", ("id", "text"))
        if action == "update_shop":
            fields["shop"] = pick([None] + nested("Shop", ("id", "name"), (2, 2)))
        if action == "create_shop":
            fields["shop"] = nested("Shop", ("id", "name"), (1, 1))[0]
        return fields

    def target(self, resource, story=None):
        """A record. The original does not always check the tenant of records that a bulk action is given."""
        id_ = m({resource[:4].lower() + "_id": R.randint(1, 3), "tag_id": R.randint(1, 3)}) if resource.endswith("Tag") and resource != "Tag" else R.randint(1, 4)
        tenant = weighted((5, 1), (2, 2), (2, "t1"), (1, False)) if story is None else story["opts"].get("tenant", False)
        return {"r": resource, "id": id_, "opts": {} if tenant is False else {"tenant": tenant}}

    def resource(self):
        return weighted((35, "Shop"), (18, "Item"), (20, "Doc"), (10, "Page"), (10, "Memo"), (5, "Tag"), (3, "Org"),
                        (2, "ShopTag"), (2, "ItemTag"))

    def with_tenant(self, request):
        tenant = self.tenant()
        if tenant is not False:
            request["opts"]["tenant"] = tenant
        return request

    def write(self):
        resource = self.resource()
        create = weighted((6, "create"), (3, "bulk_create"))
        kind = weighted((30, create), (34, "update"), (14, "destroy"), (14, "bulk_update"), (8, "bulk_destroy"), (4, "update_many"))
        if resource in ("ShopTag", "ItemTag") and "update" in kind:
            kind = create
        type_ = "update" if "update" in kind else kind.replace("bulk_", "")
        action = self.action(resource, type_)
        story = self.with_tenant({"op": kind, "r": resource, "a": action, "opts": {}})

        def make():
            if resource == "ShopTag":
                return {} if type_ == "destroy" else {"shop_id": R.randint(1, 3), "tag_id": R.randint(1, 3)}
            if resource == "ItemTag":
                return {} if type_ == "destroy" else {"item_id": R.randint(1, 3), "tag_id": R.randint(1, 3)}
            return self.input(resource, action)

        if kind == "bulk_create":
            story["inputs"] = [m(make()) for _ in range(R.randint(1, 3))]
        elif kind == "update_many":
            story["inputs"] = [[self.target(resource, story), m(make())] for _ in range(R.randint(1, 3))]
        else:
            story["input"] = m(make())
        if kind.startswith("bulk_") or kind == "update_many":
            story["opts"] |= {"return_records?": True, "return_errors?": True, "sorted?": True}
            if kind != "bulk_create":
                story["opts"]["strategy"] = weighted((3, ["atomic"]), (3, ["stream"]), (2, ["atomic_batches"]),
                                                     (5, ["atomic", "atomic_batches", "stream"]))
            if chance(10):
                story["opts"]["transaction"] = pick("all", "batch", "false")
            if kind in ("bulk_update", "bulk_destroy"):
                if chance(40):
                    story["recs"] = list({str(t["id"]): t for t in [self.target(resource, story) for _ in range(R.randint(1, 3))]}.values())
                else:
                    query = {"r": resource, "ops": []}
                    if resource in self.reads.schemas and chance(60):
                        query["ops"].append(["filter", {"e": self.reads.condition(resource, 1)}])
                    if not resource.endswith("Tag") and chance(25):
                        query["ops"].append(["sort", [["id", None]]])
                    if chance(25):
                        query["ops"].append(["tenant", self.tenant() or 1])
                    if chance(25) and resource in self.ACTIONS:
                        query |= {"a": self.action(resource, "read"), "args": m({})}
                    story["q"] = query
        elif type_ != "create":
            story["rec"] = self.target(resource)
            if chance(20) or type_ == "destroy" and "tenant" not in story["rec"]["opts"]:
                story["opts"].pop("tenant", None)
        if kind in ("create", "update") and chance(20):
            story["via"] = "input"
        elif kind in ("create", "update", "destroy") and chance(15) and "tenant" in story["opts"]:
            story["late"] = ["tenant"]
        if kind == "destroy" and chance(50):
            story["opts"]["return_destroyed?"] = True
        if kind in ("create", "update") and resource in self.reads.schemas and chance(20):
            story["opts"]["load"] = self.reads.load(resource, 1)
        return story

    def read(self):
        resource = pick(list(self.reads.schemas) + ["Shop", "Shop", "Shop", "Doc", "Item"])
        query = self.reads.query(resource)
        kind = weighted((55, "read"), (5, "stream"), (5, "count"), (4, "exists"), (5, "sum"), (5, "list"), (3, "first"),
                        (6, "aggregate"), (6, "calculate"), (6, "get"))
        if kind == "get":
            return self.with_tenant({"op": kind, "r": resource, "id": R.randint(1, 4), "opts": {"load": self.reads.load(resource, 1)}})
        if kind == "calculate" and resource in ("Shop", "Item", "Doc"):
            name = pick({"Shop": ["label", "mine", "tenant", "free", "seen_free", "seen_all"], "Item": ["shop_name", "seen_tenant"],
                         "Doc": ["shop_name", "tenant"]}[resource])
            request = self.with_tenant({"op": kind, "r": resource, "calculation": name, "opts": {}})
            request["opts"]["refs"] = m({"name": "x", "org_id": 1})
            return request
        kind = "read" if kind == "calculate" else kind
        if resource in self.ACTIONS and chance(30):
            query |= {"a": self.action(resource, "read"), "args": m({})}
            if query["a"].startswith("bypass"):
                # The original does not find what it sorts by for records of other tenants
                query["ops"] = [step for step in query["ops"] if step[0] != "sort"]
        request = {"op": kind, "q": query, "opts": {}}
        if chance(30):
            tenant = self.tenant()
            if tenant is not False:
                query["ops"].insert(0, ["tenant", tenant])
                query.pop("a", None)
        elif "a" in query and chance(40):
            query["opts"] = {}
            self.with_tenant(query)
        else:
            self.with_tenant(request)
        if kind in ("sum", "list", "first"):
            request["field"] = {"Shop": "size", "Item": "price", "Page": "number"}.get(resource, "id")
        if kind not in ("read", "stream"):
            query["ops"] = [step for step in query["ops"] if step[0] not in ("load", "aggregate", "calculate", "select")]
        if kind == "aggregate":
            request["aggregates"] = [["n", "count", {}], ["m", "count", {"query": {"filter": {"e": self.reads.condition(resource, 1)}}}]]
        if kind == "read" and resource == "Shop" and "a" not in query and chance(20):
            request["opts"]["page"] = {"k": [["limit", 2]] + ([["count", True]] if chance(40) else [])}
            query["ops"] = [step for step in query["ops"] if step[0] not in ("limit", "offset")]
            request["pages"] = pick(["next"], ["next", "prev"])
        return request

    def other(self):
        kind = weighted((4, "again"), (3, "action"), (2, "build"))
        if kind == "again":
            resource = pick("Shop", "Item", "Doc", "Memo", "Page")
            request = {"op": kind, "rec": self.target(resource), "opts": {}}
            if chance(80):
                request["load"] = self.reads.load(resource, 2) or ["id"]
            return self.with_tenant(request) if chance(40) else request
        if kind == "action":
            request = self.with_tenant({"op": kind, "r": pick("Shop", "Memo"), "a": "reveal", "opts": {}})
            if chance(40):
                request["late"] = ["tenant"]
            return request
        type_ = pick("create", "update", "read")
        resource = pick("Shop", "Item", "Doc", "Memo")
        request = self.with_tenant({"op": kind, "subject": type_, "r": resource, "a": type_, "opts": {}, "input": m({})})
        if type_ == "update":
            request["rec"] = self.target(resource)
        return request

    def order(self, json_):
        """Mnesia has no order, so only sorted queries can have a limit there. The original does not find related
        records through others there, and forgets atomic updates of streams."""
        if isinstance(json_, dict):
            if json_.get("a") == "count_items":
                json_["a"] = "update"
            if "ops" in json_ and "r" in json_:
                steps = [step[0] for step in json_["ops"]]
                if "sort" not in steps:
                    json_["ops"] = [step for step in json_["ops"] if step[0] not in ("limit", "offset")]
            if json_.get("op") == "first" and "sort" not in str(json_):
                json_["op"] = "list"
            for value in json_.values():
                self.order(value)
        elif isinstance(json_, list):
            json_[:] = [value for value in json_ if value != "item_tags" and not (isinstance(value, list) and "item_tags" in str(value[:4]))]
            for value in json_:
                self.order(value)

    def story(self):
        ops = [weighted((45, self.write), (40, self.read), (12, self.other)) for _ in range(R.randint(5, 11))]
        world = pick("Tenants", "Tenants", "TenantsTx", "TenantsMnesia")
        if world == "TenantsMnesia":
            self.order(ops)
        return {"world": world, "seed": self.seed(), "ops": ops}


# ------------------------------------------------------------------------------- Different data layers


class Layers:
    NAMES = ["A", "B", "C", "D"]

    def __init__(self):
        self.reads = Reads({
            "Author": Schema(dict(id="int", name="str", age="int", boss_id="int"),
                             dict(label="str", boss_name="str", first_title="str", busy="bool", praised="bool", book_count="int",
                                  page_count="int", titles="list", best_stars="int", review_count="int", has_praise="bool",
                                  shelf_count="int", first_label="str", long_count="int"),
                             {"boss": ("Author", False), "staff": ("Author", True), "books": ("Book", True),
                              "critiques": ("Review", True), "long_books": ("Book", True), "praised_books": ("Book", True),
                              "first_book": ("Book", False), "namesakes": ("Shelf", True)}),
            "Book": Schema(dict(id="int", title="str", pages="int", author_id="int", shelf_id="int"),
                           dict(label="str", author_name="str", older="bool", place="str", review_count="int", stars="int",
                                boss_name="str", genre_names="list", critics="list"),
                           {"author": ("Author", False), "shelf": ("Shelf", False), "reviews": ("Review", True),
                            "genres": ("Genre", True)}),
            "Review": Schema(dict(id="int", stars="int", text="str", book_id="int", critic_id="int"),
                             # Upstream crashes when a filter or sort uses `by_boss`, which is an error
                             dict(title="str", by_boss="map", author_name="str", siblings="int"),
                             {"book": ("Book", False), "critic": ("Author", False)}),
            "Shelf": Schema(dict(id="int", name="str"), dict(heavy="bool", weight="int", authors="list"),
                            {"books": ("Book", True)}),
            "Genre": Schema(dict(id="int", name="str"), dict(book_count="int"), {"books": ("Book", True)}),
        }, self.value)

    def value(self, type_):
        if type_ == "int":
            return pick(0, 1, 1, 2, 2, 3, 4, 5, 40, 100, 200)
        if type_ == "str":
            return pick(self.NAMES + ["A!", "A?"])
        return chance(50)

    def fields(self, resource, id_=None):
        some_id = lambda: pick(1, 2, 3, None)
        return {"id": id_ or R.randint(3, 9)} | {
            "Author": lambda: {"name": pick(self.NAMES), "age": pick(20, 40, 60, None), "boss_id": some_id()},
            "Book": lambda: {"title": pick(self.NAMES), "pages": pick(30, 100, 150, 300, None), "author_id": some_id(),
                             "shelf_id": some_id()},
            "Review": lambda: {"stars": R.randint(1, 5), "text": pick(self.NAMES), "book_id": some_id(), "critic_id": some_id()},
            "Shelf": lambda: {"name": pick(self.NAMES)},
            "Genre": lambda: {"name": pick(self.NAMES)},
        }[resource]()

    def seed(self):
        seeds = []
        for resource, most in (("Author", 4), ("Book", 6), ("Review", 7), ("Shelf", 3), ("Genre", 3)):
            for id_ in some(range(1, most + 1), 1, most):
                seeds.append({"op": "seed", "r": resource, "input": m(self.fields(resource, id_)), "opts": {}})
        for book, genre in some([(book, genre) for book in (1, 2, 3) for genre in (1, 2, 3)], 0, 5):
            seeds.append({"op": "seed", "r": "BookGenre", "input": m({"book_id": book, "genre_id": genre}), "opts": {}})
        return seeds

    def read(self):
        resource = weighted((35, "Author"), (30, "Book"), (15, "Review"), (10, "Shelf"), (10, "Genre"))
        query = self.reads.query(resource)
        kind = weighted((60, "read"), (5, "stream"), (6, "count"), (4, "exists"), (5, "sum"), (5, "list"), (8, "aggregate"), (7, "get"))
        if kind == "get":
            return {"op": kind, "r": resource, "id": R.randint(1, 4), "opts": {"load": self.reads.load(resource, 2)}}
        if resource == "Author" and chance(12):
            query |= {"a": "of_shelf", "args": m({"shelf": pick(self.NAMES)})}
        request = {"op": kind, "q": query, "opts": {}}
        if kind in ("sum", "list"):
            request["field"] = {"Author": "age", "Book": "pages", "Review": "stars"}.get(resource, "id")
        if kind not in ("read", "stream"):
            query["ops"] = [step for step in query["ops"] if step[0] not in ("load", "aggregate", "calculate", "select")]
        if kind == "aggregate":
            request["aggregates"] = [["n", "count", {}], ["m", "count", {"query": {"filter": {"e": self.reads.condition(resource, 1)}}}]]
        if kind == "read" and chance(12):
            request["opts"]["page"] = {"k": [["limit", 2]] + ([["count", True]] if chance(40) else [])}
            query["ops"] = [step for step in query["ops"] if step[0] not in ("limit", "offset")]
        return request

    def write(self):
        resource = weighted((4, "Author"), (6, "Book"), (4, "Review"), (1, "Shelf"))
        kind = weighted((3, "create"), (4, "update"), (2, "destroy"), (4, "bulk_update"), (2, "bulk_destroy"))
        type_ = "update" if "update" in kind else kind.replace("bulk_", "")
        action = type_
        fields = {} if type_ == "destroy" else self.fields(resource)
        if type_ == "update":
            fields.pop("id")
            fields = {name: fields[name] for name in some(fields, 1, 2)}
        if resource == "Review" and type_ == "update" and chance(35):
            action, fields = "rename", {}
        if resource == "Book" and type_ == "create" and chance(50):
            action = "create_reviews"
            nested = lambda name, keys: m({key: value for key, value in self.fields(name).items() if key in keys}, strings=True)
            fields.pop("author_id")
            fields["reviews"] = [nested("Review", ("id", "stars")) for _ in range(R.randint(0, 2))]
            fields["author"] = pick(None, nested("Author", ("id", "name")))
        story = {"op": kind, "r": resource, "a": action, "input": m(fields), "opts": {}}
        if kind.startswith("bulk_"):
            story["opts"] |= {"return_records?": True, "return_errors?": True, "sorted?": True,
                              "strategy": weighted((3, ["atomic"]), (3, ["stream"]), (5, ["atomic", "atomic_batches", "stream"]))}
            story["q"] = {"r": resource, "ops": [["filter", {"e": self.reads.condition(resource)}]]}
        elif type_ != "create":
            story["rec"] = {"r": resource, "id": R.randint(1, 4), "opts": {}}
        if kind in ("create", "update") and chance(35):
            story["opts"]["load"] = self.reads.load(resource, 2)
        return story

    def story(self):
        ops = [weighted((75, self.read), (25, self.write)) for _ in range(R.randint(4, 9))]
        self.order(ops)
        return {"world": pick("Layers", "LayersMnesia"), "seed": self.seed(), "ops": ops}

    order = Tenants.order


# --------------------------------------------------------------------------------- Loading on values


class Loads:
    """What can be loaded: names, `{name: arguments}` and `{name: what is loaded on it}`."""

    OWNER = {"plain": ["name", "label", "upper", "thing_count"], "args": {"greeting": {"salute": ["Yo", "Hey"]}},
             "nested": {"boss": "OWNER", "things": "THING"}}
    SCREW = {"plain": ["size", "double"], "args": {"times": {"by": [2, 3]}}, "nested": {}}
    PART = {"plain": ["name", "label", "upper", "screw_size", "loud", "more"], "args": {"more": {"by": [2, 5]}},
            "nested": {"owner": "OWNER", "screw": "SCREW"}}
    WRAP = {"plain": ["size", "color"], "args": {}, "nested": {}}
    INFO = {"plain": [], "args": {}, "nested": {"part": "PART", "screws": "SCREW"}}
    PAIR = {"plain": [], "args": {}, "nested": {"left": "PART", "right": "SCREW"}}
    CHOICE = {"plain": [], "args": {}, "nested": {"part": "PART", "screw": "SCREW", "many": "SCREW"}}
    FOUND = {"plain": [], "args": {}, "nested": {"owner": "OWNER", "part": "PART"}}
    THING = {
        # Without `part_owner`, because it depends on the other ones whether the owner stays on the part
        "plain": ["part_label", "parts_upper", "choice_label", "wrapped", "part_name",
                  "found", "founds", "found_union", "found_map"],
        "args": {},
        "nested": {"part": "PART", "parts": "PART", "info": "INFO", "pair": "PAIR", "choice": "CHOICE",
                   "choices": "CHOICE", "wrap": "WRAP", "wraps": "WRAP", "labelled": "PART", "owner": "OWNER", "found": "OWNER",
                   "founds": "OWNER", "found_union": "FOUND", "found_map": "FOUND"},
    }

    CALCULATIONS = {"boss", "found", "founds", "found_union", "found_map", "own_part"}

    def __init__(self, everything):
        """Without `documented.patch`, the original can not load on the fields of maps and tuples, and forgets what is
        loaded on a value when something else is loaded on it, too."""
        self.everything = everything
        if not everything:
            self.THING = self.THING | {"nested": {name: kind for name, kind in self.THING["nested"].items()
                                                  if name not in ("info", "pair", "found_map")}}

    def load(self, kind="THING", depth=3, least=1):
        what = getattr(self, kind)
        items = some(what["plain"], 0 if depth else least, 2 if kind != "THING" else 1)
        if what["args"] and chance(25):
            name = pick(list(what["args"]))
            if name not in items:
                items.append([name, {"args": m({key: pick(values) for key, values in what["args"][name].items()})}])
        known = set(map(str, items))
        for name in some(what["nested"], least if not items else 0, 3 if kind == "THING" else 1) if depth else []:
            if name in known:
                continue
            if chance(12):
                items.append(name)
            else:
                nested = self.load(what["nested"][name], depth - 1)
                # Without arguments, the original takes what is loaded on a calculation for them
                calculation = {"args": m({})} if name in self.CALCULATIONS else {}
                items.append([name, calculation | {"load": nested}] if nested else name)
        return items

    def part(self):
        self.key += 1
        part = {"key": self.key, "name": pick("a", "b", None), "count": pick(1, 5, None), "owner_id": pick(1, 2, 9, None)}
        if chance(60):
            part["screw"] = self.screw()
        return part

    def screw(self):
        self.key += 1
        return m({"key": self.key, "size": pick(1, 3, None)})

    def seed(self):
        self.key = 0
        seeds = [{"op": "create", "r": "Owner", "a": "create", "opts": {}, "input": m({"id": id_, "name": name, "boss_id": boss})}
                 for id_, name, boss in ((1, "Ada", None), (2, "Bob", 1), (3, None, 2))]
        for id_ in range(1, R.randint(2, 4)):
            thing = {"id": id_, "name": pick("x", "y"), "owner_id": pick(1, 2, 3, None)}
            part = lambda: m(self.part())
            values = {
                "part": part,
                "labelled": part,
                "parts": lambda: [part() for _ in range(R.randint(0, 3))],
                "info": lambda: m({"part": pick(None, part()), "number": 1, "screws": [self.screw() for _ in range(R.randint(0, 2))]}),
                "pair": lambda: {"t": [part(), self.screw()]},
                "choice": lambda: pick(m(self.part() | {"kind": a("part")}), self.screw(), 4, "text"),
                "choices": lambda: [pick(m(self.part() | {"kind": a("part")}), 5, [self.screw()]) for _ in range(R.randint(0, 3))],
                "wrap": lambda: R.randint(1, 9),
                "wraps": lambda: [R.randint(1, 9) for _ in range(R.randint(0, 2))],
            }
            thing |= {name: make() for name, make in values.items() if chance(75)}
            seeds.append({"op": "create", "r": "Thing", "a": "create", "opts": {}, "input": m(thing)})
        return seeds

    def paths(self, kind="THING", depth=3):
        what = getattr(self, kind)
        if depth and what["nested"] and chance(65):
            name = pick(list(what["nested"]))
            # The original does not find out what is loaded on the records of `:struct`, and on items whose constraints matter
            ends = name in self.CALCULATIONS or name == "choices"
            return [name] + ([] if ends else self.paths(what["nested"][name], depth - 1))
        return [pick(what["plain"])] if what["plain"] else []

    def op(self):
        opts = {}
        if chance(30):
            opts["actor"] = m({"id": R.randint(1, 3)})
        rec = {"r": "Thing", "id": R.randint(1, 3)}
        kind = weighted((45, "read"), (30, "load"), (12, "loaded"), (6, "action"), (7, "update"))
        if kind == "read":
            query = {"r": weighted((6, "Thing"), (1, "Owner")), "ops": []}
            query["ops"] = [["load", self.load(query["r"].upper())]]
            if chance(25) and self.everything:
                query["ops"].append(["load", self.load(query["r"].upper())])
            if chance(10) and self.everything and query["r"] == "Thing":
                query |= {"a": "loaded", "args": m({})}
            return {"op": kind, "q": query, "opts": opts}
        if kind == "load":
            query = {"r": "Thing", "ops": [["load", self.load()]] if chance(75) else []}
            if chance(20):
                query["ops"].append(["select", ["name"] + some(["part", "choice", "wrap"], 0, 2)])
            for name in ("lazy?", "reuse_values?", "strict?"):
                if chance(22):
                    opts[name] = True
            load = query["ops"][0][1] if query["ops"] and query["ops"][0][0] == "load" and chance(30) else self.load()
            return {"op": kind, "q": query, "load": load, "opts": opts}
        if kind == "loaded":
            for name in ("strict?", "unknown"):
                if chance(30):
                    opts[name] = True
            opts.pop("actor", None)
            if chance(30):
                opts["lists"] = a("any")
            load = self.load()
            paths = [path for path in (self.paths() for _ in range(6)) if path]
            return {"op": kind, "rec": rec, "load": load, "paths": paths, "opts": opts}
        if kind == "action":
            opts["load"] = self.load("OWNER")
            return {"op": kind, "r": "Thing", "a": "find", "input": m({"id": pick(1, 2, 9, None)}), "opts": opts}
        opts["load"] = self.load()
        return {"op": kind, "rec": rec, "a": "update", "input": m({"name": "z"}), "opts": opts}

    def story(self):
        return {"world": "Loads", "seed": self.seed(), "ops": [self.op() for _ in range(R.randint(4, 8))]}


KINDS = {"temporal": Temporal, "tenants": Tenants, "layers": Layers, "loads": lambda: Loads(False),
         "all_loads": lambda: Loads(True)}


def main():
    kind, count, seed = sys.argv[1], int(sys.argv[2]), sys.argv[3]
    R.seed(f"{kind} {seed}")
    world = KINDS[kind]()
    for index in range(count):
        print(json.dumps({"id": f"{kind}-{seed}-{index}"} | world.story(), separators=(",", ":")))


if __name__ == "__main__":
    main()
