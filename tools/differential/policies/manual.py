"""Replaces the checks that look at records by filters that say the same: `manual.py cases.jsonl filters.jsonl`.

The original decides such filters correctly, so its results for them say what policies with manual checks mean."""
import json
import sys


def translate(json_):
    if isinstance(json_, list):
        return [translate(item) for item in json_]
    if not isinstance(json_, dict):
        return json_
    if json_.get("c") not in ("sees", "sees_later"):
        return {key: translate(value) for key, value in json_.items()}
    if isinstance(json_.get("strict"), bool):
        return {"c": "always" if json_["strict"] else "never"}
    field = ["ref", json_["k"]]
    sees = ["and", ["not", ["call", "is_nil", field]], [">=", field, json_["min"]]]
    return {"c": "where", "d": f"sees {json_['k']} >= {json_['min']}", "e": sees}


with open(sys.argv[1]) as cases, open(sys.argv[2], "w") as filters:
    for line in cases:
        case = json.loads(line)
        for part in ("resources", "domain"):
            case[part] = translate(case[part])
        filters.write(json.dumps(case) + "\n")
