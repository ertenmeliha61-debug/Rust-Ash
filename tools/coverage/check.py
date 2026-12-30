#!/usr/bin/env python3
"""Checks that every test of Ash for Elixir is accounted for.

`upstream.tsv` lists all tests of Ash 3.43.1, as `file, line, name`. Every file in `map/` has a line for each
of the tests of some upstream files:

    file <TAB> line <TAB> name <TAB> covered <TAB> rust tests, separated by spaces [<TAB> remark]
    file <TAB> line <TAB> name <TAB> none <TAB> reason <TAB> explanation

A Rust test is named `<test binary>::<path>`, such as `suite::filter::in_with_nil`, `lib::value::tests::order`
for unit tests, and `<crate>/<binary>::<path>` for other crates than `ash`. The reasons are in REASONS.

Usage: check.py [<part of an upstream path>]    from the root of the repository
"""
import collections, glob, json, os, subprocess, sys

REASONS = {
    "elixir": "about the language: macro hygiene, compilation order, modules, processes, typespecs, stack traces",
    "impossible": "the type system of Rust rules the situation out, or the compiler reports it",
    "difference": "the behaviour is different on purpose, as docs/porting.md explains",
    "not-ported": "of something that docs/porting.md lists as not ported",
}

def rust_tests():
    """The names of all tests that run, so not of ignored ones."""
    build = ["cargo", "test", "--workspace", "--all-features", "--no-run", "--message-format", "json-render-diagnostics"]
    out = subprocess.run(build, capture_output=True, text=True)
    if out.returncode:
        sys.exit(out.stderr)
    names = set()
    for message in map(json.loads, out.stdout.splitlines()):
        if message["reason"] != "compiler-artifact" or not message["executable"] or not message["profile"]["test"]:
            continue
        crate = os.path.basename(os.path.dirname(message["manifest_path"]))
        target = message["target"]
        binary = target["name"] if target["kind"] in (["test"], ["bin"]) else "lib"
        prefix = f"{binary}::" if crate == "ash" else f"{crate}/{binary}::"
        listed, ignored = (list_tests(message["executable"], *extra) for extra in ([], ["--ignored"]))
        names.update(prefix + test for test in listed - ignored)
    return names

def environment():
    """Tests of macros need the libraries of the compiler."""
    command = ["rustc", "--print", "target-libdir"]
    libraries = subprocess.run(command, capture_output=True, text=True, check=True).stdout.strip()
    return {**os.environ, "DYLD_FALLBACK_LIBRARY_PATH": libraries, "LD_LIBRARY_PATH": libraries}

ENVIRONMENT = environment()

def list_tests(binary, *extra):
    command = [os.path.abspath(binary), "--list", "--format", "terse", *extra]
    out = subprocess.run(command, capture_output=True, text=True, check=True, env=ENVIRONMENT).stdout
    return {line[: -len(": test")] for line in out.splitlines() if line.endswith(": test")}

def main():
    only = sys.argv[1] if len(sys.argv) > 1 else ""
    upstream = [tuple(l.rstrip("\n").split("\t")) for l in open("tools/coverage/upstream.tsv")]
    upstream = [t for t in upstream if only in t[0]]
    known, problems, counts, seen = rust_tests(), [], collections.Counter(), {}
    for path in sorted(glob.glob("tools/coverage/map/*.tsv")):
        for number, line in enumerate(open(path), 1):
            fields = line.rstrip("\n").split("\t")
            where = f"{path}:{number}"
            if len(fields) < 5:
                problems.append(f"{where}: too few columns")
                continue
            key, status, value = tuple(fields[:3]), fields[3], fields[4]
            if only not in key[0]:
                continue
            if key in seen:
                problems.append(f"{where}: also in {seen[key]}")
            seen[key] = where
            if status == "covered":
                tests = value.split()
                if not tests:
                    problems.append(f"{where}: no tests")
                problems += [f"{where}: there is no test {t}" for t in tests if t not in known]
                counts["covered"] += 1
            elif status == "none":
                if value not in REASONS:
                    problems.append(f"{where}: unknown reason {value}")
                if len(fields) < 6 or len(fields[5]) < 10:
                    problems.append(f"{where}: no explanation")
                counts[value] += 1
            else:
                problems.append(f"{where}: unknown status {status}")
    wanted = set(upstream)
    problems += [f"missing: {' | '.join(t)}" for t in upstream if t not in seen]
    problems += [f"{where}: upstream has no test {' | '.join(k)}" for k, where in seen.items() if k not in wanted]
    for problem in problems[:200]:
        print(problem)
    print(f"{len(upstream)} upstream tests, {len(known)} Rust tests")
    for name, count in counts.most_common():
        print(f"  {count:5} {name}")
    print(f"{len(problems)} problems")
    sys.exit(1 if problems else 0)

main()
