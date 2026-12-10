#!/usr/bin/env python3
"""Print the integration test targets cargo would build for one package.

    scripts/test-targets.py PACKAGE FEATURES [--except GLOB]...

FEATURES is the package's own feature list as `cargo --features` takes it
(comma separated, `-` for none; entries naming another package, `dep/feat`,
are ignored). The package's default features are not added: pass them if
the command builds with them. Prints one `--test NAME` pair per line for
every `[[test]]` target (named or found by cargo in tests/) whose
required-features the list turns on, directly or through another feature,
leaving out the names that match a GLOB. ci/checks.sh uses it to run a
package's suites without the ones another step runs.

Fails when the package is unknown, or when a GLOB matches no test target
at all: an exclusion that names nothing would hide a renamed suite.
"""

import fnmatch
import json
import subprocess
import sys


def main(argv):
    if len(argv) < 2:
        sys.stderr.write(__doc__)
        return 2
    package, features = argv[0], argv[1]
    excludes = []
    rest = argv[2:]
    while rest:
        if rest[0] != "--except" or len(rest) < 2:
            sys.stderr.write(__doc__)
            return 2
        excludes.append(rest[1])
        rest = rest[2:]

    meta = json.loads(
        subprocess.run(
            ["cargo", "--color", "never", "metadata", "--no-deps", "--format-version", "1"],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
    )
    found = [p for p in meta["packages"] if p["name"] == package]
    if not found:
        sys.stderr.write(f"test-targets: no package {package} in the workspace\n")
        return 1
    pkg = found[0]

    table = pkg["features"]
    on = set()
    todo = [f for f in features.split(",") if f and f != "-" and "/" not in f]
    while todo:
        f = todo.pop()
        if f in on:
            continue
        if f not in table:
            sys.stderr.write(f"test-targets: {package} has no feature {f}\n")
            return 1
        on.add(f)
        todo.extend(x for x in table[f] if not x.startswith("dep:") and "/" not in x)

    tests = [t for t in pkg["targets"] if "test" in t["kind"]]
    for glob in excludes:
        if not any(fnmatch.fnmatchcase(t["name"], glob) for t in tests):
            sys.stderr.write(f"test-targets: --except {glob} matches no test target of {package}\n")
            return 1
    for t in sorted(tests, key=lambda t: t["name"]):
        if any(fnmatch.fnmatchcase(t["name"], g) for g in excludes):
            continue
        if set(t.get("required-features", [])) <= on:
            print("--test")
            print(t["name"])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
