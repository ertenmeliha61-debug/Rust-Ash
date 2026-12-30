#!/usr/bin/env python3
"""Random expressions with what an application can add, see `special.exs`.

    python3 special.py COUNT SEED > inputs.jsonl
"""

import json
import random
import sys

FIELDS = {
    "money": ["price", "cost", "total"],
    "int": ["n", "m", "amount", "year", "far", "five", "id"],
    "str": ["label", "other", "loud"],
    "date": ["day"],
    "dt": ["at"],
    "time": ["time"],
    "naive": ["naive"],
    "dur": ["dur"],
    "dec": ["dec"],
    "ci": ["ci"],
    "coord": ["pos", "pointed"],
    "weight": ["weight"],
    "moneys": ["prices", "child_prices"],
    "map": ["map", "meta"],
    "union": ["uni"],
}
# What is in the structs of Elixir
PATHS = {
    "date": ["year", "month", "day", "calendar", "nope"],
    "dt": ["year", "month", "day", "hour", "minute", "second", "microsecond", "time_zone", "zone_abbr", "utc_offset",
           "std_offset", "calendar"],
    "time": ["hour", "minute", "second", "microsecond", "calendar", "year"],
    "naive": ["year", "month", "day", "hour", "minute", "second", "microsecond", "calendar", "time_zone"],
    "dur": ["year", "month", "week", "day", "hour", "minute", "second", "microsecond"],
    "dec": ["sign", "coef", "exp"],
    "ci": ["string", "casted?", "lowercased?"],
    "money": ["currency", "amount", "total", "nope"],
    "coord": ["x", "y", "z"],
    "weight": ["kg", "lb"],
    "map": ["a", "b", "label", "rank", "hidden"],
    "union": ["type", "value"],
    "range": ["lower", "upper", "bounds", "empty?"],
}
FILTERS = ["op", "call", "if", "and", "or", "not", "exists"]
SCALARS = ["money", "int", "str", "date", "dt", "time", "naive", "dur", "dec", "ci", "coord", "weight", "map", "union"]


class Special:
    def __init__(self, seed):
        self.r = random.Random(seed)

    def chance(self, percent):
        return self.r.random() * 100 < percent

    def pick(self, items):
        return self.r.choice(items)

    # Values

    def value(self, kind):
        r = self.r
        if self.chance(6):
            return None
        if kind == "money":
            return {"money": [self.pick(["EUR", "EUR", "USD"]), r.randint(-3, 9)]}
        elif kind == "int":
            # Lists of 7 to 13 are shown as text.
            return self.pick([0, 1, 2, 3, 4, 5, 6, -1])
        elif kind == "str":
            return self.pick(["", "a", "ab", "abcd", "Ab", "x y"])
        elif kind == "date":
            return {"date": self.pick(["2024-02-29", "2024-03-01", "1999-12-31"])}
        elif kind == "dt":
            return {"dt": self.pick(["2024-02-29T10:11:12Z", "2024-02-29T23:59:59.123456Z"])}
        elif kind == "time":
            return {"time": self.pick(["10:11:12", "00:00:00", "23:59:59"])}
        elif kind == "naive":
            return {"ndt": self.pick(["2024-02-29T10:11:12", "1999-12-31T23:59:59"])}
        elif kind == "dur":
            return {"dur": self.pick([[0, 0, 0, 1, 2, 0, 0, 0, 0], [1, 2, 0, 0, 0, 0, 3, 0, 0]])}
        elif kind == "dec":
            return {"d": self.pick(["1.50", "-2", "0.0", "1E+3"])}
        elif kind == "ci":
            return {"ci": self.pick(["Ab", "x"])}
        elif kind == "coord":
            return {"m": [[{"a": "x"}, r.randint(0, 3)], [{"a": "y"}, {"f": self.pick(["0.5", "2.0"])}]]}
        elif kind == "weight":
            return {"m": [[{"a": "kg"}, r.randint(0, 4)]]}
        elif kind == "moneys":
            return [self.value("money") or {"money": ["EUR", 1]} for _ in range(r.randint(0, 3))]
        elif kind == "map":
            keys = r.sample([{"a": "a"}, "a", {"a": "b"}, "b"], r.randint(0, 3))
            return {"m": [[key, self.value(self.pick(["int", "str", "date"]))] for key in keys]}
        elif kind == "union":
            kind = self.pick(["n", "day", "price"])
            return {"union": [kind, self.value({"n": "int", "day": "date", "price": "money"}[kind]) or 1]}
        elif kind == "range":
            return {"range": [self.value("int"), self.pick([None, 7, 9]), self.pick(["[)", "[]", "()"])]}
        elif kind == "bool":
            return self.chance(50)

    def record(self, id):
        fields = {"id": id}
        columns = {"price": "money", "cost": "money", "prices": "moneys", "pos": "coord", "weight": "weight", "n": "int",
                   "m": "int", "label": "str", "other": "str", "day": "date", "at": "dt", "time": "time", "naive": "naive",
                   "dur": "dur", "dec": "dec", "ci": "ci", "map": "map", "uni": "union"}
        for name, kind in columns.items():
            if not self.chance(15):
                fields[name] = self.value(kind)
        if self.chance(60):
            fields["meta"] = {"meta": {"label": self.value("str"), "rank": self.value("int")}}
        if id > 1 and self.chance(70):
            fields["parent_id"] = self.r.randint(1, id - 1)
        return fields

    # Expressions

    def ref(self, kind):
        name = self.pick(FIELDS[kind])
        # Upstream does not look for the related record when a calculation needs none of its fields.
        related = self.related and name != "five" and self.chance(25)
        return {"ref": [["parent"] if related else [], name]}

    def expr(self, kind, depth=2):
        r = self.r
        if self.chance(4):
            kind = self.pick(SCALARS)
        leaf = self.value(kind) if kind not in FIELDS or self.chance(45) else self.ref(kind)
        if depth == 0 or self.chance(15):
            return leaf
        sub = lambda kind: self.expr(kind, depth - 1)
        anything = lambda: sub(self.pick(SCALARS))
        common = [
            lambda: {"if": [sub("bool"), sub(kind), sub(kind)]},
            lambda: {"call": ["fragment", [{"fn": ["nothing", 0]}]]},
            lambda: {"call": ["error", [{"mod": self.pick(["Ash.Error.Changes.InvalidAttribute",
                                                           "Ash.Error.Changes.InvalidArgument"])},
                                        {"m": [[{"a": "field"}, {"a": self.pick(["n", "label"])}],
                                               [{"a": "message"}, self.pick(["is wrong", "is %{value}"])],
                                               [{"a": "value"}, sub("int")]]}]]},
            lambda: {"op": ["||", sub(kind), sub(kind)]},
        ]
        options = {
            "money": [
                lambda: {"op": [self.pick(["+", "-"]), sub("money"), sub("money")]},
                lambda: {"op": ["*", *r.sample([sub("money"), sub("int")], 2)]},
                lambda: {"call": ["composite_type", [self.pick([
                    lambda: {"t": [self.pick(["EUR", "USD", 5]), self.value("int")]},
                    lambda: {"m": [[{"a": "currency"}, "EUR"], [{"a": "amount"}, sub("int")]]},
                    anything])(), {"type": "Elixir.Diff.MoneyType"}, *([] if self.chance(60) else [[]])]]},
                lambda: {"call": ["type", [sub("money"), {"type": "Elixir.Diff.MoneyType"}]]},
            ],
            "int": [
                lambda: {"op": [self.pick(["+", "-", "*"]), sub("int"), sub("int")]},
                lambda: {"get": [sub("money"), [{"a": self.pick(["amount", "total"])}]]},
                lambda: {"get": [sub("coord"), [{"a": "x"}]]},
                lambda: {"get": [sub(self.pick(["date", "dt"])), [{"a": self.pick(["year", "month"])}]]},
                lambda: {"call": ["distance", [sub("str"), sub("str")]]},
                lambda: {"call": ["doubled", [sub("int")]]},
                lambda: {"call": ["doubled", [anything()]]},
                lambda: {"call": [self.pick(["ets_only", "memory_only", "nowhere"]), [sub("int")]]},
                lambda: {"call": ["fragment", [{"fn": ["add", 2]}, sub("int"), sub("int")]]},
                lambda: {"call": ["lazy", [{"mfa": ["five", []]}]]},
                lambda: {"call": ["lazy", [{"mfa": ["add", [self.value("int"), self.value("int")]]}]]},
                lambda: {"call": ["type", [{"call": ["fragment", [{"fn": ["five", 0]}]]}, {"type": "integer"}]]},
            ],
            "str": [
                lambda: {"op": ["<>", sub("str"), sub("str")]},
                lambda: {"call": ["fragment", [{"fn": ["upcase", 1]}, sub("str")]]},
                lambda: {"get": [sub("money"), [{"a": "currency"}]]},
                lambda: {"call": ["fragment", [self.pick(["lower(?)", "a", "? || ?", "\\?"]), sub("str")]]},
                lambda: {"call": ["fragment", [{"fn": ["boom", 1]}, sub("str")]]},
            ],
            "bool": [
                lambda: {"op": [self.pick(["<", ">", "==", "!=", "<=", ">="]), *(sub("money") for _ in range(2))]},
                lambda: {"op": ["<", sub("money"), sub("int")]},
                lambda: {"op": ["in", sub("money"), sub("moneys")]},
                lambda: {"op": [self.pick([">=", "<="]), *r.sample([sub("weight"), sub(self.pick(["weight", "int"]))], 2)]},
                lambda: {"op": [self.pick(["<", ">", "==", "!="]), *(sub("int") for _ in range(2))]},
                lambda: {"op": ["==", sub(path), sub(path)] if (path := self.pick(SCALARS)) else []},
                lambda: {"call": ["inside", [sub(k := self.pick(["int", "int", "date"])), sub(k), sub(k)]]},
                lambda: {"call": ["cheap", [sub("money"), sub("int")]]},
                lambda: {"call": ["fragment", [{"fn": ["big", 1]}, sub("int")]]},
                lambda: {"call": ["is_nil", [anything()]]},
                lambda: {"op": ["==", self.path(depth - 1), sub("int")]},
                lambda: {self.pick(["and", "or"]): [sub("bool"), sub("bool")]},
                lambda: {"not": sub("bool")},
                lambda: {"exists": [["children"], self.filter(depth - 1)]} if self.related else {"not": sub("bool")},
            ],
            "coord": [
                # Upstream never ends when it evaluates expressions in tuples.
                lambda: {"call": ["composite_type", [{"t": [self.value("int"), {"f": "1.5"}]}, {"type": "Elixir.Diff.Coord"}]]},
                lambda: {"call": ["composite_type", [{"m": [[{"a": "x"}, sub("int")], [{"a": "y"}, {"f": "1.5"}]]},
                                                     {"type": "Elixir.Diff.Coord"}]]},
                lambda: {"call": ["type", [anything(), {"type": "Elixir.Diff.Coord"}]]},
            ],
            "weight": [lambda: {"call": ["type", [sub(self.pick(["int", "weight"])), {"type": "Elixir.Diff.Weight"}]]}],
            "map": [
                lambda: {"call": ["fragment", [{"fn": ["pair", 2]}, sub("int"), sub("str")]]},
                lambda: {"m": [[{"a": "a"}, anything()], ["b", sub("int")]]},
            ],
            "date": [lambda: {"op": ["+", sub("date"), {"dur": [0, 0, 0, 1, 0, 0, 0, 0, 0]}]}],
        }.get(kind, [])
        return self.pick(options * 3 + common if options else [lambda: leaf, *common])()

    def path(self, depth=1):
        """A path into any value."""
        kind = self.pick(list(PATHS))
        key = self.pick(PATHS[kind])
        value = self.value("range") if kind == "range" else self.expr(kind, depth)
        path = [self.pick([{"a": key}, key])]
        if kind == "union" and self.chance(60):
            path = [{"a": "value"}, {"a": self.pick(["year", "amount", "nope"])}]
        elif self.chance(8):
            path.append({"a": self.pick(["year", "a"])})
        return {"get": [value, path]}

    def filter(self, depth=2):
        """Values other than booleans are no filters. Upstream takes structs for records."""
        while True:
            expr = self.expr("bool", depth)
            if isinstance(expr, bool) or isinstance(expr, dict) and next(iter(expr)) in FILTERS:
                return expr

    # Cases

    def case(self):
        r = self.r
        op = self.pick(["eval"] * 8 + ["hydrate"] * 3 + ["read"] * 3 + ["types", "parse", "combine", "inspect"])
        self.related = op not in ("eval", "types")
        kind = self.pick(["bool", "bool", "int", "int", "money", "money", "str", "coord", "weight", "map", "moneys"])
        expr = self.path(1) if self.chance(20) else self.expr(kind)
        case = {"op": op, "resource": "Special"}
        if op == "eval":
            case.update({"expr": expr})
            if not self.chance(10):
                case["record"] = r.randrange(RECORDS)
            if self.chance(10):
                case["unknown"] = True
        elif op == "hydrate":
            case.update({"expr": expr})
            if self.chance(15):
                case["public"] = True
        elif op == "read":
            records = [self.record(id) for id in range(1, r.randint(2, 5))]
            sortable = ["total", "amount", "year", "far", "loud", "n", "label", "day", "far_sum", "last_year", "price"]
            types = {"money": "Elixir.Diff.MoneyType", "int": "integer", "str": "string", "bool": "boolean",
                     "coord": "Elixir.Diff.Coord", "weight": "Elixir.Diff.Weight", "map": "map"}
            made = self.pick(list(types))
            calculate = self.expr(made)
            load = ["total", "amount", "year", "far", "loud", "five", "first_price", "child_prices", "far_sum", "last_year"]
            # These fail for some records.
            load.append(self.pick(["strict", "pointed"]))
            case.update({
                "records": records,
                "filter": self.filter() if self.chance(75) else True,
                "sort": [[name, self.pick(["asc", "desc", "desc_nils_last"])] for name in r.sample(sortable, r.randint(0, 2))],
                "load": r.sample(load, r.randint(0, 4)),
                "calculate": calculate,
                "type": [types[made], []],
            })
            del case["resource"]
        elif op == "types":
            case.update(self.pick([
                lambda: {"operator": self.pick(["+", "-", "*", "<", ">", "in", "<=", ">=", "=="]),
                         "args": [self.expr(self.pick(["money", "int", "weight", "moneys"]), 1) for _ in range(2)]},
                lambda: {"function": "composite_type",
                         "args": [self.expr("coord", 1), {"type": "Elixir.Diff.Coord"}]},
                lambda: {"function": "get_path", "args": [self.expr("coord", 1), [{"a": self.pick(["x", "y"])}]]},
            ])())
        elif op == "combine":
            case.update({"left": self.expr("bool", 1), "right": self.expr("bool", 1)})
        else:
            filters = [
                lambda: {"m": [["distance", [self.ref("str"), self.value("str")]]]},
                lambda: {"m": [[self.pick(["price", "cost"]), {"m": [[self.pick(["less_than", "in", "eq"]), self.value(
                    self.pick(["money", "moneys", "int"]))]]}]]},
                lambda: {"m": [[self.pick(["uni", "pos", "weight", "year", "total"]), self.value(
                    self.pick(["union", "coord", "weight", "int", "money"]))]]},
                lambda: {"m": [["weight", {"m": [["greater_than_or_equal", self.value(self.pick(["int", "weight"]))]]}]]},
                self.filter,
                self.filter,
            ]
            case["filter"] = self.pick(filters)()
            if op == "inspect":
                case["fields"] = ["n", "price", "label", "day", "weight"]
            elif self.chance(30):
                case["public"] = True
        return case


RECORDS = 8

if __name__ == "__main__":
    count, seed = map(int, sys.argv[1:])
    special = Special(seed)
    print(json.dumps({"op": "records", "records": [["Special", special.record(id)] for id in range(1, RECORDS + 1)]}))
    for _ in range(count):
        print(json.dumps(special.case(), ensure_ascii=False))
