"""Chooses scenarios for the tests: `select.py <bytes> <name>...`, with scenarios in `<name>.jsonl` and what the
original does in `<name>.out`. Only those are chosen that show something that the ones before them did not, and
that always have the same outcome."""

import json
import re
import sys


def shown(scenario, outcome):
    """What happens in a scenario: operations, their results, and who waits for whom."""
    found = set()

    def visit(node, around):
        if isinstance(node, list):
            for item in node:
                visit(item, around)
        elif isinstance(node, dict):
            if "op" in node:
                name = " ".join(str(node.get(key)) for key in ("op", "action", "r", "rs"))
                found.add((around, name))
                found.add((name, json.dumps(node.get("opts"), sort_keys=True)))
                around = name
            for key, value in node.items():
                visit(value, f"{around} {key}" if key in ("hooks", "body") or key.startswith(("before", "after", "around")) else around)

    visit(scenario["workers"], "")
    before = None
    for _, states, log in outcome["steps"]:
        what = tuple((what, re.sub(r"\d+", "9", json.dumps(value))) for _, what, value in log)
        found.add((before, states, what))
        found.update(what)
        before = states
    return found


def main():
    limit, seen = int(sys.argv[1]), set()
    names = sys.argv[2:]
    for name in names:
        size = 0
        for number, (line, result) in enumerate(zip(open(f"{name}.jsonl"), open(f"{name}.out"))):
            scenario, result = json.loads(line), json.loads(result)
            if result["skip"] or result["races"] or len(result["outcomes"]) != 1:
                continue
            what = shown(scenario, result["outcomes"][0])
            scenario["id"] = f"{name.split('/')[-1]} {scenario['id']}"
            case = json.dumps({"scenario": scenario, "outcomes": result["outcomes"]}, separators=(",", ":"))
            # Small ones are easier to understand
            if len(what - seen) * 150 < len(case) or size + len(case) > limit / len(names):
                continue
            size += len(case)
            seen |= what
            print(case)


main()
