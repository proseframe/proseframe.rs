#!/usr/bin/env python3
"""Keep the company's product vocabulary out of the public-bound crates.

proseframe ships a general rich text editor. The company's product builds
its features on top of it from the outside (the app crates), and the
public crates must not name them: not in code, comments, docs, tests or
fixtures. Run by ci/checks.sh (step `vocabulary`).

Usage:
  scripts/check-product-vocabulary.py              # check
  scripts/check-product-vocabulary.py --report     # counts per term and file
  scripts/check-product-vocabulary.py --bless      # lower the baseline
  scripts/check-product-vocabulary.py --self-test  # prove it fails closed
  scripts/check-product-vocabulary.py --init       # first baseline only

Existing uses are recorded in scripts/product-vocabulary-baseline.txt, one
line per (term, file, count). The check fails when any file holds more uses
of a term than its baseline line allows, including a file with no line at
all. So the baseline can only shrink: `--bless` rewrites it from the tree
but refuses to raise any count or add any line. Raising one is a
hand edit to the baseline, visible in review.

Scope: tracked files under crates/proseframe, crates/proseframe-cosmic,
crates/proseframe-review and fixtures/documents. Binary files are skipped (the private-data guard pins
them). The terms are the list below; "citation" is deliberately not on it
(an ordinary word-processor concept, owner decision 2026-09-20).
"""
import collections
import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASELINE = os.path.join(ROOT, "scripts", "product-vocabulary-baseline.txt")
SCOPE = (
    "crates/proseframe/",
    "crates/proseframe-cosmic/",
    "crates/proseframe-review/",
    "fixtures/documents/",
)

TERMS = {
    "ink-skip": r"(?i)ink[ _-]?skip",
    "contour": r"(?i)contour",
    "ghost": r"(?i)ghost",
    "lens": r"(?i)\blens(es)?\b",
    "codebook": r"(?i)codebook",
    "code-application": r"(?i)code[ _-]?application|apply_?code|ApplyCode|RemoveCode|set_codes|CodesDisabled",
    "annotation-mode": r"(?i)annotation[ _-]?mode|Mode::Annotation",
    "excerpt": r"(?i)excerpt",
    "semantic-selection": r"(?i)semantic[ _-]?(selection|scope)|SelectSemantic|(Expand|Shrink)SemanticScope",
    "transcript": r"(?i)transcript",
    "interview": r"(?i)interview",
    "private-spec": r"spec §|spec\s+§",
    "web-app": r"(?i)\bweb[ -]app\b",
    "product-phase": r"\b[Pp]hase [A-G]\b",
    "company-name": r"\|[ \t]*Meaning[ \t]*(?=\|)"
    r"|(?P<hit>\bMeaning\b|\bmeaning[-_](annotate|contours|storybook|ui|editor))",
}


def tracked_files():
    out = subprocess.run(
        ["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True
    ).stdout.decode()
    return sorted(p for p in out.split("\0") if p and p.startswith(SCOPE))


def read_text(path):
    with open(os.path.join(ROOT, path), "rb") as f:
        data = f.read()
    if b"\0" in data[:8192]:
        return None
    return data.decode("utf-8", errors="replace")


def count(files, reader=read_text):
    counts = collections.Counter()
    compiled = {name: re.compile(rx) for name, rx in TERMS.items()}
    for path in files:
        text = reader(path)
        if text is None:
            continue
        for name, rx in compiled.items():
            if "hit" in rx.groupindex:
                n = sum(1 for m in rx.finditer(text) if m.group("hit") is not None)
            else:
                n = sum(1 for _ in rx.finditer(text))
            if n:
                counts[(name, path)] = n
    return counts


def load_baseline(path=BASELINE):
    base = {}
    if not os.path.exists(path):
        return base
    with open(path) as f:
        for i, line in enumerate(f, 1):
            line = line.rstrip("\n")
            if not line or line.startswith("#"):
                continue
            parts = line.split("\t")
            if len(parts) != 3 or not parts[2].isdigit() or parts[0] not in TERMS:
                sys.exit(f"vocabulary: baseline line {i} does not parse: {line!r}")
            base[(parts[0], parts[1])] = int(parts[2])
    return base


def write_baseline(counts, path=BASELINE):
    with open(path, "w") as f:
        f.write(
            "# Product vocabulary still in public-bound files: term<TAB>file<TAB>count.\n"
            "# May only shrink. Written by scripts/check-product-vocabulary.py --bless.\n"
        )
        for (name, p), n in sorted(counts.items()):
            f.write(f"{name}\t{p}\t{n}\n")


def over(counts, base):
    return sorted(
        (k, n, base.get(k, 0)) for k, n in counts.items() if n > base.get(k, 0)
    )


def check():
    counts = count(tracked_files())
    base = load_baseline()
    bad = over(counts, base)
    total, allowed = sum(counts.values()), sum(base.values())
    if bad:
        print("vocabulary: product vocabulary added to public-bound files:")
        for (name, p), n, b in bad:
            print(f"  {p}: {name} {n} (baseline {b})")
        print(
            "Describe the capability in general terms instead. Product features\n"
            "live in the app crates (ci/app-crates.txt)."
        )
        return 1
    shrunk = sum(1 for k, b in base.items() if counts.get(k, 0) < b)
    note = f"; {shrunk} baseline lines can shrink (--bless)" if shrunk else ""
    print(f"vocabulary: {total} uses left of {allowed} allowed{note}")
    return 0


def bless():
    counts = count(tracked_files())
    base = load_baseline()
    bad = over(counts, base)
    if bad:
        print("vocabulary: --bless only lowers the baseline; these went up:")
        for (name, p), n, b in bad:
            print(f"  {p}: {name} {n} (baseline {b})")
        return 1
    write_baseline(counts)
    print(f"vocabulary: baseline now {sum(counts.values())} uses (was {sum(base.values())})")
    return 0


def init():
    if os.path.exists(BASELINE):
        print("vocabulary: a baseline exists; --init only writes the first one")
        return 1
    counts = count(tracked_files())
    write_baseline(counts)
    print(f"vocabulary: first baseline, {sum(counts.values())} uses in {len({p for _, p in counts})} files")
    return 0


def report():
    counts = count(tracked_files())
    by_term = collections.Counter()
    for (name, _), n in counts.items():
        by_term[name] += n
    for name in TERMS:
        print(f"{by_term[name]:6d}  {name}")
    print(f"{sum(by_term.values()):6d}  total")
    return 0


def self_test():
    failures = 0

    def expect(label, cond):
        nonlocal failures
        print(f"  {'ok' if cond else 'FAIL'}: {label}")
        failures += 0 if cond else 1

    texts = {
        "a.rs": "fn draw() {} // the ink skip layer\n",
        "b.rs": "fn clean() {}\n",
        "c.md": "See spec § 4 and the web app. Meaning's contours.\n",
    }
    reader = lambda p: texts.get(p)
    counts = count(list(texts), reader)
    expect("a planted term is found", counts[("ink-skip", "a.rs")] == 1)
    expect("a clean file has no hits", not any(p == "b.rs" for _, p in counts))
    expect("spec, web app, company name, contour all found",
           all(counts[(t, "c.md")] == 1 for t in ("private-spec", "web-app", "company-name", "contour")))
    expect("a new hit over an empty baseline fails", over(counts, {}) != [])
    expect("the same counts as baseline pass", over(counts, dict(counts)) == [])
    leaks = {
        "company-name": [
            "Meaning's contours", "the editing engine for Meaning: commands",
            "in Meaning the rail", "the Meaning app", "| Meaning's surface |",
            "| it is Meaning |", "depends on meaning-annotate", "meaning_ui",
        ],
        "web-app": ["parity with the web app", "the web-app's toolbar", "Web App"],
    }
    words = {
        "company-name": [
            "| Term | Meaning |", "| Rejection | Meaning |", "|Meaning|",
            "| key | value | meaning |", "has no meaning over a rectangle",
        ],
        "web-app": [
            "Run the app, type a sentence", "so the app saves inside that if",
            "the editor asks the app to prompt for one", "a web application",
        ],
    }
    for term, samples in leaks.items():
        for t in samples:
            n = count(["x"], lambda _p, t=t: t)[(term, "x")]
            expect(f"{term} catches {t!r}", n == 1)
    for term, samples in words.items():
        for t in samples:
            n = count(["x"], lambda _p, t=t: t)[(term, "x")]
            expect(f"{term} ignores {t!r}", n == 0)
    lower = dict(counts)
    lower[("ink-skip", "a.rs")] = 0
    expect("a count above its baseline fails", over(counts, lower) != [])
    with tempfile.TemporaryDirectory() as d:
        p = os.path.join(d, "b.txt")
        write_baseline(counts, p)
        expect("the baseline round-trips", load_baseline(p) == dict(counts))
        with open(p, "a") as f:
            f.write("not a line\n")
        try:
            load_baseline(p)
            expect("a malformed baseline line fails closed", False)
        except SystemExit:
            expect("a malformed baseline line fails closed", True)
    print(f"vocabulary self-test: {'passed' if not failures else f'{failures} failed'}")
    return 1 if failures else 0


if __name__ == "__main__":
    arg = sys.argv[1] if len(sys.argv) > 1 else ""
    fn = {"": check, "--bless": bless, "--report": report, "--self-test": self_test, "--init": init}.get(arg)
    if fn is None:
        print(__doc__)
        sys.exit(0 if arg in ("-h", "--help") else 2)
    sys.exit(fn())
