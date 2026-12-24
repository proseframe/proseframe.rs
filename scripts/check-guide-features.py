#!/usr/bin/env python3
"""Check that the guides name only features the crates have.

Reads every tracked Markdown page of the README and `crates/`, and looks at
the `features = [...]` lists of this workspace's crates in `toml` blocks,
at `--features` in commands, at "the `name` feature" in sentences, and at
sentences that say a feature is on by default. A name of four letters in
a sentence is left alone: that is how a font's own features are named.
Compiles nothing.

    scripts/check-guide-features.py               check the guides
    scripts/check-guide-features.py --self-test   check the checker
"""

from pathlib import Path
import re
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
DEPENDENCY = re.compile(
    r"^\s*(?P<name>[\w-]+)\s*=\s*\{(?P<body>.*?)\}|^\s*\[(?:[\w-]+-)?dependencies\.(?P<table>[\w-]+)\](?P<rest>(?:(?!^\s*\[).)*)",
    re.MULTILINE | re.DOTALL,
)
LIST = re.compile(r"(?<![\w-])features\s*=\s*\[([^]]*)\]")
FLAG = re.compile(r"--features[ =]\"?([\w,/-]+)")
FONT_FEATURE = re.compile(r"\w{4}")
NAMED = re.compile(r"`([\w-]+)`(?:,? (?:and|or) `([\w-]+)`)? features?\b|\bfeatures? `([\w-]+)`")
NEGATED = re.compile(r"\b(?:no|not|none|off|neither|nor|without)\b|n't\b", re.IGNORECASE)


def manifest_features(text):
    section = re.search(r"^\[features\]\n(.*?)(?=^\[|\Z)", text, re.MULTILINE | re.DOTALL)
    entries = re.findall(r"^([\w-]+)\s*=\s*\[([^]]*)\]", section[1] if section else "", re.MULTILINE)
    features = {name: re.findall(r'"([^"]+)"', body) for name, body in entries}
    default = set(features.pop("default", []))
    return set(features), default


def blocks(text):
    """The page as (line, language, text): one entry a fence, and one a paragraph of prose."""
    fence, language, kept, started = None, "", [], 1
    for number, line in enumerate(text.splitlines() + [""], 1):
        marker = re.match(r"^\s*(`{3,}|~{3,})\s*([\w-]*)", line)
        closes = marker and fence and marker[1][0] == fence[0] and len(marker[1]) >= len(fence)
        if (marker and not fence) or closes or (not fence and not line.strip()):
            if kept:
                yield started, language, "\n".join(kept)
            kept, started = [], number + 1
            if marker:
                fence, language = (None, "") if closes else (marker[1], marker[2] or "text")
            continue
        kept.append(line)


def problems(page, crates):
    known = set().union(*(names for names, _ in crates.values()))
    for line, language, text in blocks(page):
        found = []
        if language == "toml":
            for entry in DEPENDENCY.finditer(text):
                name = entry["name"] or entry["table"]
                at = entry.start("name" if entry["name"] else "table")
                listed = LIST.search(entry["body"] or entry["rest"] or "")
                if name in crates and listed:
                    for feature in re.findall(r'"([^"]+)"', listed[1]):
                        if feature not in crates[name][0]:
                            found.append((at, f"{name} has no feature `{feature}`"))
        for flag in FLAG.finditer(text):
            for feature in filter(None, flag[1].split(",")):
                if feature.split("/")[-1] not in known:
                    found.append((flag.start(), f"no crate here has a feature `{feature}`"))
        if not language:
            for named in NAMED.finditer(text):
                for feature in filter(None, named.groups()):
                    if feature not in known and not FONT_FEATURE.fullmatch(feature):
                        found.append((named.start(), f"no crate here has a feature `{feature}`"))
            for sentence in re.finditer(r"[^.!?]*\bon by default\b[^.!?]*", text):
                claimed = set(re.findall(r"`([\w-]+)`", sentence[0])) & crates["proseframe"][0]
                wrong = sorted(claimed - crates["proseframe"][1])
                if wrong and not NEGATED.search(sentence[0]):
                    at = sentence.start() + sentence[0].index("on by default")
                    found.append((at, f"`{'`, `'.join(wrong)}` is not on by default"))
        for at, message in found:
            yield line + text.count("\n", 0, at), message


def self_test():
    manifest = '[features]\ndefault = []\nautomerge = ["dep:automerge"]\ngpui = [\n  "x",\n]\n\n[dependencies]\nother = []\n'
    crates = {"proseframe": manifest_features(manifest)}
    assert crates["proseframe"] == ({"automerge", "gpui"}, set()), crates
    toml = "```toml\n[dependencies]\n{}\n```\n"
    cases = [
        (toml.format('proseframe = { version = "0.2", features = ["automerge", "gpui"] }'), []),
        (toml.format('proseframe = { version = "0.2", features = ["gpui-git"] }'), [3]),
        (toml.format('proseframe = { version = "0.2", features = [\n  "gpui-git",\n] }'), [3]),
        (toml.format('gpui_platform = { git = "x", features = ["font-kit"] }'), []),
        ('```toml\n[dependencies.proseframe]\nversion = "0.2"\nfeatures = ["made-up"]\n```\n', [2]),
        ("```sh\ncargo test --features automerge,made-up\n```\n", [2]),
        ("```sh\ncargo test --features proseframe/automerge\n```\n", []),
        ("One line.\n\nTurn on\nthe `gpui-git` feature.\n", [4]),
        ("The `automerge` and `made-up` features.\n", [1]),
        ("The font's `smcp` feature draws small capitals.\n", []),
        ("The `automerge` feature is on by default.\n", [1]),
        ("Turn on `automerge`. No feature is on by default.\n", []),
        ("`automerge` is not on by default.\n", []),
        ("Spell checking is on by default.\n", []),
    ]
    for page, expected in cases:
        got = [line for line, _ in problems(page, crates)]
        assert got == expected, (page, expected, list(problems(page, crates)))
    print(f"{len(cases)} cases passed.")


def main():
    if "--self-test" in sys.argv[1:]:
        return self_test()
    tracked = subprocess.check_output(["git", "ls-files", "-z", "README.md", "crates"], cwd=ROOT).decode().split("\0")
    crates = {
        Path(name).parent.name: manifest_features((ROOT / name).read_text())
        for name in tracked
        if re.fullmatch(r"crates/[\w-]+/Cargo\.toml", name)
    }
    pages = [name for name in tracked if name.endswith(".md") and (ROOT / name).is_file()]
    errors = [
        f"{name}:{line}: {message}"
        for name in pages
        for line, message in problems((ROOT / name).read_text(), crates)
    ]
    print("\n".join(errors + [f"Checked the features {len(pages)} pages name; {len(errors)} errors."]))
    return bool(errors)


if __name__ == "__main__":
    raise SystemExit(main())
