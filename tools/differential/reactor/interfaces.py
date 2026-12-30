#!/usr/bin/env python3
"""Writes the resources and domains of `interfaces.json` with the macros, and calls of the functions that they make.

    python3 interfaces.py interfaces.json .../tests/differential/reactor/interfaces_macros.rs
"""

import json
import sys

ACTIONS = {
    "read": "read", "search": "read", "one": "read", "create": "create", "write": "create", "put": "create", "update": "update",
    "edit": "update", "raise": "update", "destroy": "destroy", "drop": "destroy", "hide": "destroy", "total": "action",
    "greet": "action", "touch": "action",
}
SUBJECTS = {"read": "query", "action": "input"}


def term(value):
    """A value of an option, in the syntax of the macros."""
    if value is None:
        return "nil"
    if isinstance(value, bool):
        return str(value).lower()
    if isinstance(value, str) and value.startswith(":"):
        return value
    if isinstance(value, (str, int)):
        return json.dumps(value)
    if isinstance(value, list):
        return "[" + ", ".join(map(term, value)) + "]"
    return "%{" + ", ".join(f"{key}: {term(item)}" for key, item in value.items()) + "}"


def keyword(value):
    return "[" + ", ".join(f"{key}: {keyword(item) if key in ('page', 'bulk_options') else term(item)}" for key, item in value.items()) + "]"


def custom_input(spec):
    lines = [f"allow_nil? {term(spec.get('allow_nil?') is not False)}"]
    if spec.get("to") or spec.get("using"):
        parts = [f"to :{spec['to']}"] if spec.get("to") else []
        parts += ["using super::name_of"] if spec.get("using") else []
        lines.append("transform { " + "  ".join(parts) + " }")
    return f"custom_input :{spec['name']}, :{spec['type']} {{ {'  '.join(lines)} }}"


def define(spec, in_domain):
    args = [f"{{:optional, :{arg[1:]}}}" if arg.startswith("?") else f":{arg}" for arg in spec["args"]]
    options = [f"action :{spec['action']}", f"args [{', '.join(args)}]"]
    # The macro of a domain does not see the actions
    if in_domain:
        options.append(f"type :{ACTIONS[spec['action']]}")
        if spec["action"] == "one" and not any(spec.get(key) for key in ("get?", "get_by", "get_by_identity")):
            options.append("get? true")
    for key in ("get?", "get_by", "get_by_identity", "not_found_error?", "require_reference?", "exclude_inputs"):
        if spec.get(key) is not None:
            options.append(f"{key} {term(spec[key])}")
    if spec.get("default_options") is not None:
        options.append(f"default_options {keyword(spec['default_options'])}")
    options += map(custom_input, spec.get("custom_inputs") or [])
    return f"define :{spec['name']} {{\n            " + "\n            ".join(options) + "\n        }"


def calculation_arg(arg):
    if isinstance(arg, str):
        return f":{arg}"
    if arg[0] == "optional":
        rest = f", {term(arg[2])}" if len(arg) > 2 else ""
        return f"{{:optional, {calculation_arg(arg[1])}{rest}}}"
    return f"{{:{arg[0]}, :{arg[1]}}}"


def define_calculation(spec):
    options = [f"calculation :{spec['calculation']}", f"args [{', '.join(map(calculation_arg, spec['args']))}]"]
    if spec.get("exclude_inputs"):
        options.append(f"exclude_inputs {term(spec['exclude_inputs'])}")
    options += map(custom_input, spec.get("custom_inputs") or [])
    return f"define_calculation :{spec['name']} {{ {'  '.join(options)} }}"


def function(case, call):
    """An expression with the result of a call."""
    if call["kind"] == "calculate":
        spec = next(spec for spec in case["calculations"] if spec["name"] == call["function"])
        args = []
        for index, arg in enumerate(spec["args"]):
            optional = isinstance(arg, list) and arg[0] == "optional"
            name = arg[1] if optional else arg
            value = f"record(post, &call, {index})" if name == "_record" else f"arg(&call, {index})"
            args.append((f"Some({value})" if index < len(call["args"]) else "None") if optional else value)
        return f"HOST::{spec['name']}({', '.join([*args, '()'])}).show()"

    spec = next(spec for spec in case["interfaces"] if spec["name"] == call["function"])
    type_, name = ACTIONS[spec["action"]], spec["name"]
    keyed = type_ in ("read", "update", "destroy")
    get = bool(spec.get("get?") or keyed and (spec.get("get_by") or spec.get("get_by_identity")))
    args = []
    if type_ in ("update", "destroy") and spec.get("require_reference?") is not False and not get:
        args.append("reference(post, &call[\"reference\"])")
    if keyed and spec.get("get_by_identity") and not spec.get("get_by"):
        # Domains do not see the keys of an identity
        args += ["identity(&call)"] if case.get("domain") else ["key(&call, 0)", "key(&call, 1)"]
    elif keyed:
        args += [f"key(&call, {index})" for index, _ in enumerate(spec.get("get_by") or [])]
    for index, arg in enumerate(spec["args"]):
        given = index < len(call["args"])
        args.append((f"Some(arg(&call, {index}))" if given else "None") if arg.startswith("?") else f"arg(&call, {index})")

    opts, params = "call_opts(post, &call[\"opts\"])", call.get("params")
    if call["kind"] == "can":
        args = ["decode(&call[\"actor\"])", *args]
        return f"HOST::can_{name}({', '.join([*args, 'given(&call)', opts])}).show()"
    if call["kind"] == "subject":
        prefix = SUBJECTS.get(type_, "changeset")
        return f"HOST::{prefix}_to_{name}({', '.join([*args, 'given(&call)', opts])}).show()"
    if isinstance(params, list):
        return f"HOST::{name}_many({', '.join([*args, 'inputs(&call)', opts])}).show()"
    many = (call.get("reference") or [""])[0] in ("query", "records")
    stream = (call.get("opts") or {}).get("stream?") and not get and spec["action"] != "one"
    suffix = "_many" if many else "_stream" if stream else ""
    show = {"destroy": "show_destroyed()", "action": f"show_value({str(spec['action'] != 'touch').lower()})"}.get(type_, "show()")
    return f"HOST::{name}{suffix}({', '.join([*args, 'given(&call)', opts])}).{'show()' if suffix else show}"


def main():
    source, target = sys.argv[1:]
    cases = json.load(open(source))["cases"]
    out = ["// Generated by tools/differential/reactor/interfaces.py.", "use super::*;", ""]
    entries = []
    for case in cases:
        id_, in_domain = case["id"], case.get("domain")
        interfaces = [f"namespace {case['namespace']}"] if case.get("namespace") else []
        interfaces += [define(spec, in_domain) for spec in case["interfaces"]] + list(map(define_calculation, case["calculations"]))
        body = "\n        ".join(interfaces)
        namespace = "".join(part.capitalize() for part in (case.get("namespace") or "").strip(":").split("_"))
        host = (f"Domain{id_}" if in_domain else f"Post{id_}") + namespace
        if in_domain:
            out.append(f"post! {{ Post{id_}, \"Iface.Post{id_}\", Domain{id_}, {{}} }}")
            out.append(f"domain! {{\n    pub Domain{id_}, name: \"Iface.Domain{id_}\";\n    resources {{ resource Post{id_} {{\n        {body}\n    }} }}\n}}")
        else:
            out.append(f"post! {{ Post{id_}, \"Iface.Post{id_}\", IfaceDomain, {{\n        {body}\n    }} }}")
        calls = [f"        {index} => {function(case, call).replace('HOST', host)}," for index, call in enumerate(case["calls"])]
        out.append(f"fn case{id_}(post: Resource, index: usize, call: &Json) -> Json {{\n    match index {{\n" + "\n".join(calls)
                   + "\n        _ => unreachable!(),\n    }\n}")
        entries.append(f"        {id_} => (Post{id_}::resource(), case{id_}),")
    out.append("pub type Call = fn(Resource, usize, &Json) -> Json;")
    out.append("pub fn case(id: u64) -> (Resource, Call) {\n    match id {\n" + "\n".join(entries) + "\n        _ => unreachable!(),\n    }\n}")
    open(target, "w").write("\n".join(out) + "\n")


main()
