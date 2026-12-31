#!/usr/bin/env python3
"""Remove the code comments from the repository's own files, or fail on any.

The repository writes no code comments. The reasons for a change go in its
commit message. This tool removes every comment from the files in scope and,
with --check, fails on any comment it would remove, naming file and line.
Its keep rules are the whole allowlist: there is no baseline.

Usage:
  scripts/strip-comments.py                 rewrite every file in scope, in place
  scripts/strip-comments.py PATH...         rewrite these files only
  scripts/strip-comments.py --check [PATH...]
                                            fail on each comment it would remove
  scripts/strip-comments.py --staged        the same check on the lines the staged
                                            changes add (the pre-commit hook; for a
                                            merge, lines new against every parent)
  scripts/strip-comments.py --stats [PATH...]
                                            rewrite nothing; count what is removed
                                            and what is kept, per kind and rule
  scripts/strip-comments.py --self-test     run the cases in
                                            scripts/testdata/strip-comments

In scope: the tracked Rust (.rs), TOML (.toml), Python (.py, or a Python
shebang) and shell (.sh, or a sh or bash shebang) files, outside vendor/,
third-party/, fixtures/transcripts/ and this tool's own cases.

Kept, each by a rule (the names --stats counts):
  published-docs     doc comments in crates/proseframe/src that rustdoc
                     publishes: on a bare `pub` item, an `impl` block, an
                     exported macro, a variant or item of a `pub` enum or
                     trait, an item of a trait impl, and the inner docs of a
                     module that is `pub mod` all the way from lib.rs, the
                     docs a macro of the file or of a module above it
                     turns into a published item, and
                     the crate docs of every proseframe target (its
                     missing_docs lint asks for them)
  macro-docs         doc comments passed to a local macro that reads their
                     text (`#[doc = $x:literal]`), such as the import
                     parser's `rules!`, whose docs `--rules` prints
  teaching-examples  every comment in crates/proseframe-examples
  story-docs         doc comments on a `#[story]` item (the storybook shows them)
  cli-docs           doc comments on a clap-derived type (Parser, Args,
                     Subcommand, ValueEnum) and inside it (they are --help)
  unsafe-docs        doc comments on an `unsafe fn` or `unsafe trait`
                     (clippy's missing_safety_doc reads them)
  safety             a `// SAFETY:` comment block
  attribution        a paragraph with a copyright line (a year) or SPDX
                     tag, or naming a license and what was ported from
                     where; then the paragraphs of its block that name a
                     license or say what was ported
  directive          comments a tool reads: shebangs, shellcheck, Python
                     pragmas (noqa, type:, pragma, fmt:, pylint:, ruff:,
                     mypy:, pyright:, isort:) and encoding lines, the
                     test-clock (`// wall-clock:`) and test-quality
                     (`// test-quality:`) markers, the PDF writer's
                     `// stage4-only:begin` and `// stage4-only:end` lines
                     (that line alone; crates/pdf-prep/build.rs reads them),
                     and proseframe's `# Tested with GPUI <rev>.` line that
                     crates/check-gpui-versions.sh reads
  script-help        the header comment block of a shell script that
                     prints its own lines as help (reads "$0")

Lexing: Rust by its own rules (strings, raw strings with hashes, byte and C
strings, char literals against lifetimes, nested block comments); Python by
the standard tokenize module; shell by quoting, substitutions, parameter
expansions and heredocs (a heredoc fed to python3 or `bash -s` is lexed as
that language, any other heredoc is data); TOML by its four string forms.

Blank lines: removing a comment line removes the line. A blank line left
next to another blank line, at the start of a file or a block (after an
opening bracket, a Python `:` line or a shell then, do or else), after an
attribute or a kept doc comment, or before a closing bracket, goes too, and
an opening bracket left facing its lone closing one on the next line joins
it. Nothing else is moved, so rustfmt may still want to rejoin lines a
removed comment had held apart.
"""

import bisect
import difflib
import io
import os
import re
import subprocess
import sys
import tokenize
from collections import Counter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CASES = "scripts/testdata/strip-comments"
EXCLUDED = ("vendor/", "third-party/", "fixtures/transcripts/", CASES + "/")
PUBLISHED_SRC = "crates/proseframe/src/"
TEACHING = "crates/proseframe-examples/"


class LexError(Exception):
    pass


class Comment:
    __slots__ = ("start", "end", "style", "keep")

    def __init__(self, start, end, style, keep=""):
        self.start = start
        self.end = end
        self.style = style
        self.keep = keep


def line_starts(text):
    starts = [0]
    find = text.find
    i = find("\n")
    while i >= 0:
        starts.append(i + 1)
        i = find("\n", i + 1)
    return starts


RS_TOKEN = re.compile(
    r"""
     (?P<lc>//)
    |(?P<bc>/\*)
    |(?P<raw>(?<![\w])(?:br|cr|r)(?P<h>\#*)")
    |(?P<str>(?:(?<![\w])[bc])?")
    |(?P<chr>(?<![\w])b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]{1,8}\}|[^\n])|[^\\'\n\r\t])')
    |(?P<q>')
    """,
    re.X,
)
RS_STR_BODY = re.compile(r'[^"\\]*(?:\\.[^"\\]*)*"', re.S)
RS_BLOCK = re.compile(r"/\*|\*/")


def lex_rust(text):
    comments, strings = [], []
    n = len(text)
    pos = 0
    if text.startswith("#!") and not text.startswith("#!["):
        pos = text.find("\n")
        pos = n if pos < 0 else pos
    search = RS_TOKEN.search
    while True:
        m = search(text, pos)
        if not m:
            break
        kind = m.lastgroup
        s = m.start()
        if kind == "lc":
            e = text.find("\n", s)
            e = n if e < 0 else e
            if text.startswith("///", s) and not text.startswith("////", s):
                style = "outer"
            elif text.startswith("//!", s):
                style = "inner"
            else:
                style = "line"
            comments.append(Comment(s, e, style))
            pos = e
        elif kind == "bc":
            depth = 1
            e = None
            for b in RS_BLOCK.finditer(text, m.end()):
                if b.group() == "/*":
                    depth += 1
                else:
                    depth -= 1
                    if depth == 0:
                        e = b.end()
                        break
            if e is None:
                raise LexError(f"unterminated block comment at offset {s}")
            body = text[s:e]
            if body.startswith("/**") and not body.startswith("/***") and body != "/**/":
                style = "outer"
            elif body.startswith("/*!"):
                style = "inner"
            else:
                style = "block"
            comments.append(Comment(s, e, style))
            pos = e
        elif kind == "raw":
            close = '"' + m.group("h")
            e = text.find(close, m.end())
            if e < 0:
                raise LexError(f"unterminated raw string at offset {s}")
            e += len(close)
            strings.append((s, e))
            pos = e
        elif kind == "str":
            b = RS_STR_BODY.match(text, m.end())
            if not b:
                raise LexError(f"unterminated string at offset {s}")
            strings.append((s, b.end()))
            pos = b.end()
        elif kind == "chr":
            strings.append((s, m.end()))
            pos = m.end()
        else:
            pos = m.end()
    return comments, strings


def blank_out(segment, fill):
    if "\n" not in segment:
        return fill * len(segment)
    return "\n".join(fill * len(part) for part in segment.split("\n"))


def mask_rust(text, comments, strings):
    spans = sorted([(c.start, c.end, " ") for c in comments] + [(s, e, "_") for s, e in strings])
    parts = []
    pos = 0
    for s, e, fill in spans:
        parts.append(text[pos:s])
        parts.append(blank_out(text[s:e], fill))
        pos = e
    parts.append(text[pos:])
    return "".join(parts)


def bracket_end(masked, i):
    depth = 0
    n = len(masked)
    while i < n:
        c = masked[i]
        if c == "[":
            depth += 1
        elif c == "]":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return n


def bracket_start(masked, j):
    depth = 0
    while j >= 0:
        c = masked[j]
        if c == "]":
            depth += 1
        elif c == "[":
            depth -= 1
            if depth == 0:
                return j
        j -= 1
    return -1


ITEM_HEAD = re.compile(
    r"(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:unsafe|async|const|default)\s+|extern\s+\S+\s+)*"
    r"(?:fn|impl|mod|enum|struct|trait|union|macro_rules!)(?:\b|$)"
)


def last_segment(s):
    depth = 0
    cut = 0
    for i, c in enumerate(s):
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        elif c == "," and depth == 0:
            cut = i + 1
    return s[cut:]


def strip_leading_attrs(s):
    s = s.lstrip()
    while s.startswith("#[") or s.startswith("#!["):
        end = bracket_end(s, s.index("["))
        s = s[end:].lstrip()
    return s


def strip_attrs(header):
    s = " ".join(strip_leading_attrs(header).split())
    if not ITEM_HEAD.match(s):
        s = " ".join(strip_leading_attrs(last_segment(s)).split())
    return s


def item_after(masked, e):
    n = len(masked)
    i = e
    attrs = []
    while True:
        while i < n and masked[i].isspace():
            i += 1
        if masked.startswith("#[", i):
            j = bracket_end(masked, i + 1)
            attrs.append(masked[i:j])
            i = j
        else:
            break
    return attrs, " ".join(masked[i:i + 300].split())


def attrs_before(masked, s):
    attrs = []
    j = s - 1
    while True:
        while j >= 0 and masked[j].isspace():
            j -= 1
        if j < 0 or masked[j] != "]":
            return attrs
        k = bracket_start(masked, j)
        if k < 1 or masked[k - 1] != "#":
            return attrs
        attrs.append(masked[k - 1:j + 1])
        j = k - 2


def scope_chains(masked, positions):
    chains = {}
    stack = []
    last = -1
    k = 0
    total = len(positions)
    for m in re.finditer(r"[{};]", masked):
        p = m.start()
        while k < total and positions[k] < p:
            chains[positions[k]] = [h for _, h in stack]
            k += 1
        c = m.group()
        if c == "{":
            stack.append((p, masked[last + 1:p]))
        elif c == "}":
            if stack:
                stack.pop()
        last = p
    while k < total:
        chains[positions[k]] = [h for _, h in stack]
        k += 1
    return chains


FN = re.compile(r"\bfn\b")
PUB_ITEM = re.compile(r"pub\s")
IMPL_ITEM = re.compile(r"(?:unsafe\s+)?impl\b")
PUB_OPEN_CONTAINER = re.compile(r"pub\s+(?:unsafe\s+)?(?:enum|trait)\b")
PUB_MOD = re.compile(r"pub\s+mod\b")
IMPL_FOR = re.compile(r"(?:unsafe\s+)?impl\b.*\bfor\b")
TRANSPARENT = re.compile(
    r"\b(?:fn|impl|mod|enum|struct|trait|union|match|if|else|loop|while|for|let|unsafe|async|move|return|in|where)\b|[=|]"
)
UNSAFE_ITEM = re.compile(
    r"(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?unsafe\s+(?:extern\s+\S+\s+)?(?:fn|trait)\b"
)
STORY_ATTR = re.compile(r"#\[\s*(?:::)?(?:\w+\s*::\s*)*story\s*[(\]]")
CLAP_DERIVE = re.compile(r"#\[\s*derive\s*\([^\]]*\b(?:Parser|Args|Subcommand|ValueEnum)\b")
RUST_MARKER = re.compile(r"^//\s*(?:wall-clock|test-quality)\s*:")
STAGES_MARKER = re.compile(r"^//\s*stage4-only:(?:begin|end)\s*$")
RUST_SAFETY = re.compile(r"^(?://|/\*)\s*(?:SAFETY|Safety)\s*:")


def published_outer(chain, item, attrs):
    headers = [strip_attrs(h) for h in chain]
    if any(FN.search(h) for h in headers):
        return False
    if PUB_ITEM.match(item) or IMPL_ITEM.match(item):
        return True
    if item.startswith("macro_rules!") and any("macro_export" in a for a in attrs):
        return True
    for h in reversed(headers):
        if PUB_OPEN_CONTAINER.match(h) or IMPL_FOR.match(h):
            return True
        if h and not TRANSPARENT.search(h):
            continue
        return False
    return False


def published_inner(chain, path, reader):
    headers = [strip_attrs(h) for h in chain]
    if any(FN.search(h) for h in headers):
        return False
    if any(not PUB_MOD.match(h) for h in headers):
        return False
    return module_public(path, reader)


MOD_DECL = r"^[ \t]*(pub(?:\s*\([^)]*\))?\s+)?mod\s+{}\s*;"


def module_public(path, reader, seen=None):
    rel = path[len(PUBLISHED_SRC):]
    if rel in ("lib.rs", "main.rs"):
        return True
    parts = rel[:-3].split("/")
    if parts[-1] == "mod":
        parts = parts[:-1]
    if not parts:
        return True
    name = parts[-1]
    parent_dir = "/".join(parts[:-1])
    if parent_dir:
        candidates = [parent_dir + ".rs", parent_dir + "/mod.rs"]
    else:
        candidates = ["lib.rs"]
    for candidate in candidates:
        parent = PUBLISHED_SRC + candidate
        masked = masked_source(parent, reader)
        if masked is None:
            continue
        m = re.search(MOD_DECL.format(re.escape(name)), masked, re.M)
        if not m:
            continue
        vis = m.group(1)
        if vis is None or vis.strip() != "pub":
            return False
        return module_public(parent, reader)
    return True


_masked_cache = {}


def masked_source(path, reader):
    key = (reader, path)
    if key not in _masked_cache:
        text = reader(path)
        if text is None:
            _masked_cache[key] = None
        else:
            comments, strings = lex_rust(text)
            _masked_cache[key] = mask_rust(text, comments, strings)
    return _masked_cache[key]


def body_of(text, c):
    raw = text[c.start:c.end]
    if raw.startswith("///") or raw.startswith("//!"):
        return raw[3:]
    if raw.startswith("//"):
        return raw[2:]
    if raw.startswith("#"):
        return raw[1:]
    return raw


def blocks_of(text, comments, starts):
    blocks = []
    prev_line = None
    prev_style = None
    for c in comments:
        li = bisect.bisect_right(starts, c.start) - 1
        own = text[starts[li]:c.start].strip() == ""
        single = not own or c.style == "block" or "\n" in text[c.start:c.end]
        if (not single and blocks and prev_line is not None and li == prev_line + 1
                and c.style == prev_style):
            blocks[-1].append(c)
        else:
            blocks.append([c])
        if single:
            prev_line = None
            prev_style = None
        else:
            prev_line = li
            prev_style = c.style
    return blocks


LICENSE_ID = re.compile(
    r"\b(?:MIT|Apache[- ]2\.0|Apache License|BSD(?:-[234]-Clause)?|MPL-2\.0|ISC|Zlib|"
    r"[AL]?GPL(?:-?[23](?:\.0)?)?|Unlicense|CC0(?:-1\.0)?)\b"
)
COPYRIGHT = re.compile(
    r"(?i)\bcopyright\s*(?:\(c\)|©)?\s*\d{4}|\(c\)\s*\d{4}|©\s*\d{4}|SPDX-License-Identifier"
)
PORT = re.compile(r"(?i)\b(?:ported from|port of|adapted from|translated from|copied from|vendored from|based on)\b")
ATTR_HEADING = re.compile(r"(?i)^\s*#+\s*(?:attribution|licen[cs]e|credits|notice)s?\s*$")


def mark_attribution(text, block):
    paragraphs = [[]]
    for c in block:
        if body_of(text, c).strip() == "":
            paragraphs.append([c])
            paragraphs.append([])
        else:
            paragraphs[-1].append(c)
    groups = []
    for group in paragraphs:
        if not group:
            continue
        separator = len(group) == 1 and body_of(text, group[0]).strip() == ""
        words = " ".join(body_of(text, c) for c in group)
        groups.append((group, separator, words))
    found = any(not sep and (COPYRIGHT.search(w) or (LICENSE_ID.search(w) and PORT.search(w)))
                for _, sep, w in groups)
    if not found:
        return
    keep = []
    for group, sep, words in groups:
        keep.append(not sep and bool(COPYRIGHT.search(words) or LICENSE_ID.search(words) or PORT.search(words)))
    content = [i for i, (_, sep, _) in enumerate(groups) if not sep]
    for n, i in enumerate(content):
        if not keep[i] and ATTR_HEADING.match(groups[i][2]) and n + 1 < len(content) and keep[content[n + 1]]:
            keep[i] = True
    for i, (_, sep, _) in enumerate(groups):
        if not sep:
            continue
        before = [j for j in content if j < i]
        after = [j for j in content if j > i]
        keep[i] = bool(before and after and keep[before[-1]] and keep[after[0]])
    for i, (group, _, _) in enumerate(groups):
        if keep[i]:
            for c in group:
                if not c.keep:
                    c.keep = "attribution"


MACRO_DEF = re.compile(r"macro_rules!\s*(\w+)\s*\{")
MACRO_READS_DOCS = re.compile(r"#\[\s*doc\s*=\s*\$")
MACRO_FORWARDS_ATTRS = re.compile(r"#\[\s*\$\w+\s*:\s*meta\b")
INVOCATION = re.compile(r"(\w+)\s*!$")
CRATE_ROOT = re.compile(
    r"crates/proseframe/(?:build\.rs|src/main\.rs|src/bin/[^/]+(?:/main)?\.rs|"
    r"(?:tests|benches|examples)/[^/]+(?:/main)?\.rs)$"
)


def doc_macros(masked):
    reads, forwards = set(), set()
    for m in MACRO_DEF.finditer(masked):
        depth = 0
        end = len(masked)
        for i in range(m.end() - 1, len(masked)):
            c = masked[i]
            if c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
                if depth == 0:
                    end = i
                    break
        body = masked[m.end():end]
        if MACRO_READS_DOCS.search(body):
            reads.add(m.group(1))
        if MACRO_FORWARDS_ATTRS.search(body):
            forwards.add(m.group(1))
    return reads, forwards


def inherited_doc_macros(path, reader):
    names = set()
    rel = path[len(PUBLISHED_SRC):]
    while rel not in ("lib.rs", "main.rs"):
        parts = rel[:-3].split("/")
        if parts[-1] == "mod":
            parts = parts[:-1]
        if not parts:
            break
        parent_dir = "/".join(parts[:-1])
        candidates = [parent_dir + ".rs", parent_dir + "/mod.rs"] if parent_dir else ["lib.rs"]
        parent = None
        for candidate in candidates:
            masked = masked_source(PUBLISHED_SRC + candidate, reader)
            if masked is not None:
                parent = candidate
                break
        if parent is None:
            break
        if "macro_rules!" in masked:
            names |= doc_macros(masked)[1]
        rel = parent
    return names


def invoked_macro(chain, names):
    for h in reversed(chain):
        h = strip_attrs(h)
        m = INVOCATION.search(h)
        if m and m.group(1) in names:
            return True
        if FN.search(h):
            return False
    return False


def decide_rust(path, text, comments, strings, reader):
    if path.startswith(TEACHING):
        for c in comments:
            c.keep = "teaching-examples"
        return
    published = path.startswith(PUBLISHED_SRC) and not path.startswith(PUBLISHED_SRC + "bin/")
    docs = [c for c in comments if c.style in ("outer", "inner")]
    masked = None
    chains = {}
    reads = forwards = set()
    if docs:
        masked = mask_rust(text, comments, strings)
        chains = scope_chains(masked, [c.start for c in docs])
        if "macro_rules!" in masked:
            reads, forwards = doc_macros(masked)
        if published:
            forwards = forwards | inherited_doc_macros(path, reader)
    for c in docs:
        chain = chains[c.start]
        if reads and invoked_macro(chain, reads):
            c.keep = "macro-docs"
        elif published and forwards and invoked_macro(chain, forwards):
            c.keep = "published-docs"
        elif c.style == "inner" and not chain and CRATE_ROOT.match(path):
            c.keep = "published-docs"
        elif c.style == "outer":
            attrs, item = item_after(masked, c.end)
            attrs = attrs_before(masked, c.start) + attrs
            if published and published_outer(chain, item, attrs):
                c.keep = "published-docs"
            elif any(STORY_ATTR.match(a) for a in attrs):
                c.keep = "story-docs"
            elif any(CLAP_DERIVE.match(a) for a in attrs) or any(
                CLAP_DERIVE.search(h) for h in chain if not FN.search(strip_attrs(h))
            ):
                c.keep = "cli-docs"
            elif UNSAFE_ITEM.match(item):
                c.keep = "unsafe-docs"
        elif published and published_inner(chain, path, reader):
            c.keep = "published-docs"
    for c in comments:
        if c.style == "line" and not c.keep and STAGES_MARKER.match(text[c.start:c.end]):
            c.keep = "directive"
    starts = line_starts(text)
    for block in blocks_of(text, comments, starts):
        head = text[block[0].start:block[0].end]
        rule = ""
        if RUST_SAFETY.match(head):
            rule = "safety"
        elif any(RUST_MARKER.match(text[c.start:c.end]) for c in block):
            rule = "directive"
        if rule:
            for c in block:
                if not c.keep:
                    c.keep = rule
            continue
        mark_attribution(text, block)


def lex_python(text):
    starts = line_starts(text)
    comments = []
    try:
        for tok in tokenize.generate_tokens(io.StringIO(text).readline):
            if tok.type == tokenize.COMMENT:
                s = starts[tok.start[0] - 1] + tok.start[1]
                e = starts[tok.end[0] - 1] + tok.end[1]
                comments.append(Comment(s, e, "line"))
    except (tokenize.TokenError, SyntaxError) as err:
        raise LexError(f"Python does not tokenize: {err}")
    return comments


PY_PRAGMA = re.compile(r"#\s*(?:noqa\b|type\s*:|pragma\b|pylint\s*:|fmt\s*:|ruff\s*:|mypy\s*:|pyright\s*:|isort\s*:)")
PY_CODING = re.compile(r"^[ \t\f]*#.*?coding[:=][ \t]*[-\w.]+")


def decide_hash(path, text, comments, kind):
    starts = line_starts(text)
    for c in comments:
        if c.keep:
            continue
        raw = text[c.start:c.end]
        li = bisect.bisect_right(starts, c.start) - 1
        if li == 0 and c.start == 0 and raw.startswith("#!"):
            c.keep = "directive"
        elif kind == "python" and (PY_PRAGMA.search(raw) or (li < 2 and PY_CODING.match(raw))):
            c.keep = "directive"
        elif kind == "shell" and re.match(r"#\s*shellcheck\s", raw):
            c.keep = "directive"
        elif kind == "toml" and re.match(r"#\s*Tested with GPUI [0-9a-f]{40}\.", raw):
            c.keep = "directive"
    for block in blocks_of(text, comments, starts):
        mark_attribution(text, block)


SH_HEREDOC = re.compile(r"<<(-?)[ \t]*(?:'([A-Za-z_]\w*)'|\"([A-Za-z_]\w*)\"|\\?([A-Za-z_]\w*))")
SH_WORD_BREAK = " \t\n;&|()<>"


class ShellLexer:
    def __init__(self, text):
        self.text = text
        self.n = len(text)
        self.comments = []
        self.pending = []

    def run(self):
        i = 0
        if self.text.startswith("#!"):
            e = self.text.find("\n")
            e = self.n if e < 0 else e
            self.comments.append(Comment(0, e, "line", "directive"))
            i = e
        self.code(i, None)
        return self.comments

    def code(self, i, close):
        t = self.text
        n = self.n
        depth = 0
        while i < n:
            c = t[i]
            if c == "\n":
                i += 1
                if self.pending:
                    i = self.bodies(i)
                continue
            if c == "#" and (i == 0 or t[i - 1] in SH_WORD_BREAK):
                e = t.find("\n", i)
                e = n if e < 0 else e
                self.comments.append(Comment(i, e, "line"))
                i = e
                continue
            if c == "\\":
                i += 2
                continue
            if c == "'":
                e = t.find("'", i + 1)
                i = n if e < 0 else e + 1
                continue
            if c == '"':
                i = self.dquote(i + 1)
                continue
            if c == "`":
                i = self.backtick(i + 1)
                continue
            if c == "$":
                if t.startswith("$((", i):
                    i = self.arith(i + 3)
                    continue
                nx = t[i + 1:i + 2]
                if nx == "(":
                    i = self.code(i + 2, ")")
                    continue
                if nx == "{":
                    i = self.brace(i + 2)
                    continue
                if nx == "'":
                    i = self.ansi(i + 2)
                    continue
                i += 2 if nx and nx != "\n" else 1
                continue
            if c == "<" and t.startswith("<<", i) and not t.startswith("<<<", i):
                m = SH_HEREDOC.match(t, i)
                if m:
                    line_start = t.rfind("\n", 0, i) + 1
                    head = t[line_start:i]
                    if re.search(r"\bpython3?\b", head):
                        kind = "python"
                    elif re.search(r"\b(?:ba)?sh\s+-s\b", head):
                        kind = "shell"
                    else:
                        kind = "data"
                    delim = m.group(2) or m.group(3) or m.group(4)
                    self.pending.append((delim, m.group(1) == "-", kind))
                    i = m.end()
                    continue
            if close == ")":
                if c == "(":
                    depth += 1
                elif c == ")":
                    if depth == 0:
                        return i + 1
                    depth -= 1
            i += 1
        return i

    def bodies(self, i):
        t = self.text
        pending, self.pending = self.pending, []
        for delim, tabs, kind in pending:
            start = i
            while i < self.n:
                e = t.find("\n", i)
                e = self.n if e < 0 else e
                line = t[i:e]
                if (line.lstrip("\t") if tabs else line) == delim:
                    self.body(start, i, kind)
                    i = e + 1
                    break
                i = e + 1
            else:
                raise LexError(f"heredoc {delim} is not closed")
        return i

    def body(self, s, e, kind):
        text = self.text[s:e]
        if kind == "python":
            found = lex_python(text)
        elif kind == "shell":
            sub = ShellLexer(text)
            sub.code(0, None)
            found = sub.comments
        else:
            return
        for c in found:
            self.comments.append(Comment(c.start + s, c.end + s, c.style, c.keep))

    def dquote(self, i):
        t = self.text
        while i < self.n:
            c = t[i]
            if c == "\\":
                i += 2
            elif c == '"':
                return i + 1
            elif c == "`":
                i = self.backtick(i + 1)
            elif c == "$" and t.startswith("$((", i):
                i = self.arith(i + 3)
            elif c == "$" and t.startswith("$(", i):
                i = self.code(i + 2, ")")
            elif c == "$" and t.startswith("${", i):
                i = self.brace(i + 2)
            else:
                i += 1
        return i

    def backtick(self, i):
        t = self.text
        while i < self.n:
            c = t[i]
            if c == "\\":
                i += 2
            elif c == "`":
                return i + 1
            else:
                i += 1
        return i

    def brace(self, i):
        t = self.text
        depth = 0
        while i < self.n:
            c = t[i]
            if c == "\\":
                i += 2
                continue
            if c == "'":
                e = t.find("'", i + 1)
                i = self.n if e < 0 else e + 1
                continue
            if c == '"':
                i = self.dquote(i + 1)
                continue
            if c == "$" and t.startswith("$(", i):
                i = self.code(i + 2, ")")
                continue
            if c == "$" and t.startswith("${", i):
                i = self.brace(i + 2)
                continue
            if c == "{":
                depth += 1
            elif c == "}":
                if depth == 0:
                    return i + 1
                depth -= 1
            i += 1
        return i

    def arith(self, i):
        t = self.text
        depth = 0
        while i < self.n:
            c = t[i]
            if c == "(":
                depth += 1
            elif c == ")":
                if depth == 0 and t.startswith("))", i):
                    return i + 2
                depth -= 1
            i += 1
        return i

    def ansi(self, i):
        t = self.text
        while i < self.n:
            c = t[i]
            if c == "\\":
                i += 2
            elif c == "'":
                return i + 1
            else:
                i += 1
        return i


SH_SELF_READ = re.compile(r"\b(?:sed|awk|grep|head|tail|cat)\b[^\n]*\s(?:\"\$0\"|\$0(?=[\s;|)>]|$))", re.M)


def decide_shell(path, text, comments):
    if SH_SELF_READ.search(text):
        starts = line_starts(text)
        for li, s in enumerate(starts):
            e = starts[li + 1] - 1 if li + 1 < len(starts) else len(text)
            line = text[s:e].strip()
            if line and not line.startswith("#"):
                header_end = s
                break
        else:
            header_end = len(text)
        for c in comments:
            if c.start < header_end and not c.keep:
                c.keep = "script-help"
    decide_hash(path, text, comments, "shell")


TOML_TOKEN = re.compile(r"#|\"\"\"|'''|\"|'")
TOML_ML_BASIC = re.compile(r'(?:[^"\\]|\\.|"(?!""))*""""{0,2}', re.S)
TOML_BASIC = re.compile(r'(?:[^"\\\n]|\\.)*"')


def lex_toml(text):
    comments = []
    n = len(text)
    i = 0
    while True:
        m = TOML_TOKEN.search(text, i)
        if not m:
            break
        tok = m.group()
        s = m.start()
        if tok == "#":
            e = text.find("\n", s)
            e = n if e < 0 else e
            comments.append(Comment(s, e, "line"))
            i = e
        elif tok == '"""':
            b = TOML_ML_BASIC.match(text, m.end())
            if not b:
                raise LexError(f"unterminated string at offset {s}")
            i = b.end()
        elif tok == "'''":
            e = text.find("'''", m.end())
            if e < 0:
                raise LexError(f"unterminated string at offset {s}")
            e += 3
            while e < n and text[e] == "'" and e - (text.find("'''", m.end()) + 3) < 2:
                e += 1
            i = e
        elif tok == '"':
            b = TOML_BASIC.match(text, m.end())
            if not b:
                raise LexError(f"unterminated string at offset {s}")
            i = b.end()
        else:
            e = text.find("'", m.end())
            if e < 0:
                raise LexError(f"unterminated string at offset {s}")
            i = e + 1
    return comments


def kind_of(path, reader):
    if path.endswith(".rs"):
        return "rust"
    if path.endswith(".toml"):
        return "toml"
    if path.endswith(".py"):
        return "python"
    if path.endswith((".sh", ".bash")):
        return "shell"
    name = os.path.basename(path)
    if "." in name and not path.startswith(".githooks/"):
        return None
    text = reader(path)
    if not text or not text.startswith("#!"):
        return None
    first = text.split("\n", 1)[0]
    if "python" in first:
        return "python"
    if re.search(r"\b(?:ba|da|z)?sh\b", first):
        return "shell"
    return None


def analyze(path, text, kind, reader):
    if kind == "rust":
        comments, strings = lex_rust(text)
        decide_rust(path, text, comments, strings, reader)
    elif kind == "python":
        comments = lex_python(text)
        if path.startswith(TEACHING):
            for c in comments:
                c.keep = "teaching-examples"
        decide_hash(path, text, comments, "python")
    elif kind == "shell":
        comments = ShellLexer(text).run()
        if path.startswith(TEACHING):
            for c in comments:
                c.keep = "teaching-examples"
        decide_shell(path, text, comments)
    else:
        comments = lex_toml(text)
        if path.startswith(TEACHING):
            for c in comments:
                c.keep = "teaching-examples"
        decide_hash(path, text, comments, "toml")
    comments.sort(key=lambda c: c.start)
    return comments


OPENERS = {"{": "}", "(": ")", "[": "]"}
CLOSERS = ("}", ")", "]")


def join_pieces(pieces):
    acc = pieces[0]
    for p in pieces[1:]:
        if acc.strip() == "":
            acc = acc + p.lstrip(" \t")
        elif acc[-1:] in (" ", "\t") and p[:1] in (" ", "\t"):
            acc = acc + p.lstrip(" \t")
        elif acc[-1:] in ("(", "[", "{", "<") and p[:1] in (" ", "\t"):
            acc = acc + p.lstrip(" \t")
        elif acc[-1:] in (" ", "\t") and p[:1] in (")", "]", "}", ",", ";", ">"):
            acc = acc.rstrip(" \t") + p
        else:
            acc = acc + p
    return acc


def remove(text, spans, kind, kept_doc_lines=()):
    if not spans:
        return text
    lines = text.split("\n")
    total = len(lines)
    body_end = total - 1 if text.endswith("\n") else total
    starts = line_starts(text)
    cuts = {}
    for s, e in spans:
        li = bisect.bisect_right(starts, s) - 1
        while True:
            ls = starts[li]
            le = ls + len(lines[li])
            cuts.setdefault(li, []).append((max(s, ls) - ls, min(e, le) - ls))
            if e <= le:
                break
            li += 1
    new = list(lines)
    deleted = [False] * total
    for li, parts in cuts.items():
        orig = lines[li]
        parts.sort()
        pieces = []
        pos = 0
        for a, b in parts:
            pieces.append(orig[pos:a])
            pos = max(pos, b)
        rest = orig[pos:]
        pieces.append(rest)
        joined = join_pieces(pieces)
        if joined.strip() == "":
            deleted[li] = True
        else:
            if rest.strip() == "":
                joined = joined.rstrip(" \t")
            new[li] = joined
    kept_docs = set(kept_doc_lines)

    def blank(i):
        return i < body_end and not deleted[i] and new[i].strip() == ""

    removed_lines = list(deleted)
    i = 0
    while i < body_end:
        if not removed_lines[i] or (i > 0 and removed_lines[i - 1]):
            i += 1
            continue
        j = i
        while j < body_end and removed_lines[j]:
            j += 1
        p = i - 1
        while p >= 0 and deleted[p]:
            p -= 1
        prev = new[p] if p >= 0 else None
        nxt = new[j] if j < body_end else None
        prev_s = prev.strip() if prev is not None else None
        if nxt is not None and blank(j) and (
            prev is None
            or prev_s == ""
            or prev.rstrip()[-1:] in OPENERS
            or (kind == "python" and prev.rstrip().endswith(":"))
            or (kind == "shell" and re.search(r"(?:^|[\s;])(?:then|do|else)$", prev.rstrip()))
            or (kind == "rust" and prev_s.startswith("#[") and prev_s.endswith("]"))
            or p in kept_docs
        ):
            deleted[j] = True
        elif prev is not None and prev_s == "" and (nxt is None or nxt.lstrip()[:1] in CLOSERS):
            deleted[p] = True
        elif (prev is not None and nxt is not None and prev.rstrip()[-1:] in OPENERS
              and re.fullmatch(re.escape(OPENERS[prev.rstrip()[-1]]) + r"[)\]}]*[;,]?", nxt.strip())):
            new[p] = prev.rstrip() + nxt.lstrip()
            deleted[j] = True
        i = j
    out = [new[k] for k in range(total) if not deleted[k]]
    result = "\n".join(out)
    if text.endswith("\n") and not result.endswith("\n") and result:
        result += "\n"
    return result


def strip_text(path, text, kind, reader):
    comments = analyze(path, text, kind, reader)
    removed = [c for c in comments if not c.keep]
    if not removed:
        return text, comments
    starts = line_starts(text)
    kept_doc_lines = []
    if kind == "rust":
        for c in comments:
            if c.keep and c.style in ("outer", "inner"):
                kept_doc_lines.append(bisect.bisect_right(starts, c.start) - 1)
    return remove(text, [(c.start, c.end) for c in removed], kind, kept_doc_lines), comments


def in_scope(path):
    return not path.startswith(EXCLUDED)


def tracked():
    out = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True).stdout
    return [p for p in out.decode("utf-8", "surrogateescape").split("\0") if p and in_scope(p)]


def disk_reader(base):
    def read(path):
        full = os.path.join(base, path)
        if not os.path.isfile(full) or os.path.islink(full):
            return None
        with open(full, encoding="utf-8", newline="") as f:
            return f.read()
    return read


def index_reader():
    cache = {}

    def read(path):
        if path not in cache:
            r = subprocess.run(["git", "show", f":{path}"], cwd=ROOT, capture_output=True)
            cache[path] = r.stdout.decode("utf-8") if r.returncode == 0 else None
        return cache[path]
    return read


def files_to_scan(paths, reader):
    chosen = []
    for p in paths:
        if not in_scope(p):
            continue
        kind = kind_of(p, reader)
        if kind:
            chosen.append((p, kind))
    return chosen


def first_line(text, c):
    raw = text[c.start:c.end].split("\n", 1)[0].strip()
    return raw if len(raw) <= 90 else raw[:87] + "..."


def kind_label(kind, c):
    if kind == "rust":
        return {"outer": "rust ///", "inner": "rust //!", "line": "rust //", "block": "rust /*"}[c.style]
    return kind


def findings(path, kind, text, reader, added=None):
    try:
        comments = analyze(path, text, kind, reader)
    except LexError as err:
        return [f"{path}: cannot be read as {kind}: {err}"]
    starts = line_starts(text)
    out = []
    for c in comments:
        if c.keep:
            continue
        li = bisect.bisect_right(starts, c.start) - 1
        if added is not None:
            last = bisect.bisect_right(starts, max(c.start, c.end - 1)) - 1
            lines = added.get(path, set())
            if not any(k + 1 in lines for k in range(li, last + 1)):
                continue
        out.append(f"{path}:{li + 1}: {first_line(text, c)}")
    return out


_disk = []


def disk_findings(item):
    if not _disk:
        _disk.append(disk_reader(ROOT))
    reader = _disk[0]
    path, kind = item
    text = reader(path)
    return [] if text is None else findings(path, kind, text, reader)


def run_check(files, reader, added=None):
    if added is None and len(files) > 64:
        from concurrent.futures import ProcessPoolExecutor
        with ProcessPoolExecutor() as pool:
            results = list(pool.map(disk_findings, files, chunksize=16))
    else:
        results = []
        for path, kind in files:
            text = reader(path)
            if text is not None:
                results.append(findings(path, kind, text, reader, added))
    problems = [line for found in results for line in found]
    for line in problems:
        print(line)
    if problems:
        sys.stdout.flush()
        print(f"strip-comments: {len(problems)} comment(s) above; this repository writes no code comments "
              f"(AGENTS.md). Remove them with: scripts/strip-comments.py <paths>",
              file=sys.stderr)
        return 1
    return 0


def run_write(files, reader):
    changed = 0
    failed = 0
    for path, kind in files:
        text = reader(path)
        if text is None:
            continue
        try:
            new, _ = strip_text(path, text, kind, reader)
        except LexError as err:
            print(f"{path}: cannot be read as {kind}: {err}", file=sys.stderr)
            failed += 1
            continue
        if new != text:
            with open(os.path.join(ROOT, path), "w", encoding="utf-8", newline="") as f:
                f.write(new)
            changed += 1
    print(f"strip-comments: rewrote {changed} file(s)")
    return 1 if failed else 0


def run_stats(files, reader):
    removed = Counter()
    kept = Counter()
    removed_lines = Counter()
    for path, kind in files:
        text = reader(path)
        if text is None:
            continue
        comments = analyze(path, text, kind, reader)
        for c in comments:
            label = kind_label(kind, c)
            lines = text.count("\n", c.start, c.end) + 1
            if c.keep:
                kept[(c.keep, label)] += lines
            else:
                removed[label] += 1
                removed_lines[label] += lines
    print("removed (comments, lines):")
    for label in sorted(removed):
        print(f"  {label:10} {removed[label]:8} {removed_lines[label]:8}")
    print(f"  {'total':10} {sum(removed.values()):8} {sum(removed_lines.values()):8}")
    print("kept (lines), by rule and kind:")
    for (rule, label) in sorted(kept):
        print(f"  {rule:18} {label:10} {kept[(rule, label)]:8}")
    print(f"  {'total':29} {sum(kept.values()):8}")
    return 0


def staged_files():
    out = subprocess.run(["git", "diff", "--cached", "--name-only", "-z", "--no-renames", "--diff-filter=ACMRT"],
                         cwd=ROOT, check=True, capture_output=True).stdout.decode("utf-8", "surrogateescape")
    return [p for p in out.split("\0") if p]


HUNK = re.compile(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@", re.M)


def staged_added_lines(paths):
    r = subprocess.run(["git", "rev-parse", "--git-path", "MERGE_HEAD"], cwd=ROOT, capture_output=True, text=True)
    merge_head = os.path.join(ROOT, r.stdout.strip()) if r.returncode == 0 else ""
    has_head = subprocess.run(["git", "rev-parse", "--verify", "-q", "HEAD"], cwd=ROOT,
                              capture_output=True).returncode == 0
    parents = ["HEAD"] if has_head else []
    if merge_head and os.path.isfile(merge_head):
        with open(merge_head) as f:
            parents += [line.strip() for line in f if line.strip()]
    added = {}
    for path in paths:
        common = None
        for parent in parents:
            out = subprocess.run(["git", "diff", "--cached", "-U0", "--no-renames", parent, "--", path],
                                 cwd=ROOT, capture_output=True).stdout.decode("utf-8", "replace")
            lines = set()
            for m in HUNK.finditer(out):
                start = int(m.group(1))
                count = 1 if m.group(2) is None else int(m.group(2))
                lines.update(range(start, start + count))
            common = lines if common is None else common & lines
        if common is None:
            text = index_reader()(path) or ""
            common = set(range(1, text.count("\n") + 2))
        added[path] = common
    return added


def self_test():
    base = os.path.join(ROOT, CASES)
    failures = 0
    cases = 0
    for case in sorted(os.listdir(base)):
        inp = os.path.join(base, case, "in")
        exp = os.path.join(base, case, "out")
        if not os.path.isdir(inp):
            continue
        read_in = disk_reader(inp)
        read_out = disk_reader(exp)
        for dirpath, _, names in os.walk(inp):
            for name in sorted(names):
                rel = os.path.relpath(os.path.join(dirpath, name), inp)
                kind = kind_of(rel, read_in)
                if not kind:
                    continue
                cases += 1
                text = read_in(rel)
                want = read_out(rel)
                try:
                    got, _ = strip_text(rel, text, kind, read_in)
                except LexError as err:
                    got = f"<LexError: {err}>"
                if got != want:
                    failures += 1
                    print(f"self-test: {case}/{rel}: the output differs from {case}/out/{rel}", file=sys.stderr)
                    for line in difflib.unified_diff((want or "").splitlines(), got.splitlines(),
                                                     "expected", "got", lineterm="", n=1):
                        print("  " + line, file=sys.stderr)
                    continue
                again, _ = strip_text(rel, got, kind, read_out)
                if again != got:
                    failures += 1
                    print(f"self-test: {case}/{rel}: a second run changes the output", file=sys.stderr)
    if cases == 0:
        print("self-test: no cases found", file=sys.stderr)
        return 1
    if failures:
        print(f"self-test: {failures} of {cases} case files failed", file=sys.stderr)
        return 1
    print(f"self-test: {cases} case files pass")
    return 0


def main(argv):
    os.chdir(ROOT)
    args = list(argv)
    if args and args[0] in ("-h", "--help"):
        print(__doc__)
        return 0
    if args[:1] == ["--self-test"]:
        return self_test()
    if args[:1] == ["--staged"]:
        reader = index_reader()
        paths = staged_files()
        files = files_to_scan(paths, reader)
        return run_check(files, reader, staged_added_lines([p for p, _ in files]))
    mode = "write"
    if args[:1] in (["--check"], ["--stats"]):
        mode = args.pop(0)[2:]
    reader = disk_reader(ROOT)
    files = files_to_scan(args if args else tracked(), reader)
    if mode == "check":
        return run_check(files, reader)
    if mode == "stats":
        return run_stats(files, reader)
    return run_write(files, reader)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
