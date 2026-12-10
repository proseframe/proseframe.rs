#!/usr/bin/env python3
"""Local documentation preview with suggested changes.

Serves the Proseframe markdown docs as a small site (sidebar + body) and lets
the reader edit a page in the browser. Edits are saved as suggestions in a
separate directory that mirrors the docs tree; the source files are never
written. Standard library only. See README.md next to this file.
"""

import argparse
import difflib
import json
import os
import re
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))

HOME_PATH = "README.md"
NAV_FILES = ("_nav.md", "SUMMARY.md")
CORE_MARK = "\u2605"

STATIC = {
    "/": ("index.html", "text/html; charset=utf-8"),
    "/index.html": ("index.html", "text/html; charset=utf-8"),
    "/app.css": ("app.css", "text/css; charset=utf-8"),
    "/app.js": ("app.js", "text/javascript; charset=utf-8"),
    "/vendor/marked.min.js": ("vendor/marked.min.js", "text/javascript; charset=utf-8"),
}


class Docs:
    def __init__(self, docs_root, home, suggestions_root):
        self.docs_root = os.path.realpath(docs_root)
        self.home = os.path.realpath(home)
        self.suggestions_root = os.path.realpath(suggestions_root)

    def _inside(self, root, rel):
        """Join `rel` onto `root`, refusing anything that escapes it."""
        if not isinstance(rel, str) or not rel or "\0" in rel:
            raise PathError("missing path")
        if os.path.isabs(rel) or ".." in rel.replace("\\", "/").split("/"):
            raise PathError("path escapes the root")
        if not rel.endswith(".md"):
            raise PathError("only markdown pages")
        full = os.path.realpath(os.path.join(root, rel))
        if os.path.commonpath([full, root]) != root or full == root:
            raise PathError("path escapes the root")
        return full

    def source_file(self, rel):
        if rel == HOME_PATH:
            return self.home
        return self._inside(self.docs_root, rel)

    def suggestion_file(self, rel):
        self.source_file(rel)
        return self._inside(self.suggestions_root, rel)

    def read_source(self, rel):
        path = self.source_file(rel)
        if not os.path.isfile(path):
            raise NotFound(rel)
        with open(path, encoding="utf-8") as f:
            return f.read()

    def read_suggestion(self, rel):
        path = self.suggestion_file(rel)
        if not os.path.isfile(path):
            return None
        with open(path, encoding="utf-8") as f:
            return f.read()

    def has_suggestion(self, rel):
        try:
            return os.path.isfile(self.suggestion_file(rel))
        except PathError:
            return False

    def suggest(self, rel, content):
        source = self.read_source(rel)
        path = self.suggestion_file(rel)
        if content == source:
            self._remove(path)
            return False
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8", newline="") as f:
            f.write(content)
        return True

    def discard(self, rel):
        self._remove(self.suggestion_file(rel))

    def _remove(self, path):
        if os.path.isfile(path):
            os.remove(path)
        parent = os.path.dirname(path)
        while parent != self.suggestions_root and parent.startswith(self.suggestions_root):
            try:
                os.rmdir(parent)
            except OSError:
                break
            parent = os.path.dirname(parent)

    def diff(self, rel):
        source = self.read_source(rel)
        suggestion = self.read_suggestion(rel)
        if suggestion is None:
            return ""
        return "".join(
            difflib.unified_diff(
                source.splitlines(keepends=True),
                suggestion.splitlines(keepends=True),
                fromfile="a/" + rel,
                tofile="b/" + rel,
            )
        )

    def title_of(self, full, fallback):
        try:
            with open(full, encoding="utf-8") as f:
                in_fence = False
                for line in f:
                    if line.lstrip().startswith(("```", "~~~")):
                        in_fence = not in_fence
                    elif not in_fence:
                        m = re.match(r"#\s+(.+?)\s*#*\s*$", line)
                        if m:
                            return m.group(1)
        except OSError:
            pass
        return fallback

    def node(self, rel, children=None, title=None):
        full = self.source_file(rel)
        fallback = title or os.path.basename(rel)
        node = {
            "path": rel,
            "title": self.title_of(full, fallback),
            "children": children or [],
            "hasSuggestion": self.has_suggestion(rel),
        }
        if rel == HOME_PATH:
            node["home"] = True
        return node

    def tree(self):
        home = self.node(HOME_PATH)
        for name in NAV_FILES:
            nav = os.path.join(self.docs_root, name)
            if os.path.isfile(nav):
                return [home] + self._tree_from_nav(nav, home)
        return [home] + self._tree_from_dir("")

    def _tree_from_dir(self, rel_dir):
        full_dir = os.path.join(self.docs_root, rel_dir)
        files, dirs = [], []
        for name in sorted(os.listdir(full_dir), key=str.lower):
            if name.startswith("."):
                continue
            if os.path.isdir(os.path.join(full_dir, name)):
                dirs.append(name)
            elif name.endswith(".md") and name not in NAV_FILES:
                files.append(name)
        nodes = []
        if "README.md" in files:
            files.remove("README.md")
            if rel_dir:
                nodes.append(self.node(rel_dir + "/README.md"))
        nodes += [self.node(_join(rel_dir, name)) for name in files]
        for name in dirs:
            sub = _join(rel_dir, name)
            children = self._tree_from_dir(sub)
            readme = sub + "/README.md"
            if os.path.isfile(os.path.join(self.docs_root, readme)):
                section = self.node(readme, [c for c in children if c["path"] != readme])
            elif children:
                section = {
                    "path": None,
                    "title": _sentence_case(name),
                    "children": children,
                    "hasSuggestion": False,
                }
            else:
                continue
            section["section"] = True
            nodes.append(section)
        return nodes

    def _tree_from_nav(self, nav_file, home=None):
        """mdBook SUMMARY style: a nested bullet list of links.

        A star after a link (`- [Title](page.md) ★`) marks a core page: one
        most readers reach, or one that most needs a human eye.
        """
        root = {"children": []}
        stack = [(-1, root)]
        with open(nav_file, encoding="utf-8") as f:
            for line in f:
                m = re.match(r"^(\s*)[-*+]\s+(.*\S)\s*$", line)
                if not m:
                    continue
                indent = len(m.group(1).expandtabs(4))
                text = m.group(2)
                link = re.match(r"^\[([^\]]+)\]\(([^)\s]*)\)(.*)$", text)
                if link:
                    label, target = link.group(1), link.group(2).split("#")[0]
                    core = CORE_MARK in link.group(3)
                    rel = _normalize(target)
                    if rel is None or rel == "":
                        node = {"path": None, "title": label, "children": [], "hasSuggestion": False}
                    elif rel == HOME_PATH:
                        if home is not None and core:
                            home["core"] = True
                        continue
                    else:
                        try:
                            node = self.node(rel, title=label)
                        except PathError:
                            continue
                        if core:
                            node["core"] = True
                else:
                    node = {"path": None, "title": text, "children": [], "hasSuggestion": False}
                while stack[-1][0] >= indent:
                    stack.pop()
                stack[-1][1]["children"].append(node)
                stack.append((indent, node))
        _mark_sections(root["children"])
        return root["children"]


class PathError(Exception):
    pass


class NotFound(Exception):
    pass


def _join(a, b):
    return b if not a else a + "/" + b


def _normalize(target):
    if not target or re.match(r"^[a-z]+:", target, re.I):
        return None
    norm = os.path.normpath(target).replace(os.sep, "/")
    return "" if norm == "." else norm


def _mark_sections(nodes):
    for node in nodes:
        if node["children"]:
            node["section"] = True
            _mark_sections(node["children"])


def _sentence_case(name):
    words = re.sub(r"[-_]+", " ", name).strip()
    return words[:1].upper() + words[1:]


def make_handler(docs):
    class Handler(BaseHTTPRequestHandler):
        server_version = "docs-preview/1"

        def log_message(self, fmt, *args):
            sys.stderr.write("%s %s\n" % (self.command, fmt % args))

        def _send(self, status, body, content_type):
            data = body.encode("utf-8") if isinstance(body, str) else body
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(data)

        def _json(self, status, obj):
            self._send(status, json.dumps(obj), "application/json; charset=utf-8")

        def _guard(self, fn):
            try:
                fn()
            except PathError as e:
                self._json(400, {"ok": False, "error": str(e)})
            except NotFound as e:
                self._json(404, {"ok": False, "error": "no such page: %s" % e})
            except (ValueError, KeyError) as e:
                self._json(400, {"ok": False, "error": "bad request: %s" % e})

        def do_GET(self):
            url = urlparse(self.path)
            query = parse_qs(url.query)
            path = query.get("path", [""])[0]
            if url.path in STATIC:
                name, ctype = STATIC[url.path]
                with open(os.path.join(HERE, name), "rb") as f:
                    self._send(200, f.read(), ctype)
            elif url.path == "/api/tree":
                self._guard(lambda: self._json(200, docs.tree()))
            elif url.path == "/api/page":
                def page():
                    source = docs.read_source(path)
                    self._json(200, {
                        "source": source,
                        "suggestion": docs.read_suggestion(path),
                        "title": docs.title_of(docs.source_file(path), os.path.basename(path)),
                    })
                self._guard(page)
            elif url.path == "/api/diff":
                self._guard(lambda: self._send(200, docs.diff(path), "text/plain; charset=utf-8"))
            elif url.path == "/api/config":
                self._json(200, {
                    "docsRoot": os.path.relpath(docs.docs_root, REPO).replace(os.sep, "/"),
                    "home": os.path.relpath(docs.home, REPO).replace(os.sep, "/"),
                })
            else:
                self._json(404, {"ok": False, "error": "not found"})

        def do_POST(self):
            url = urlparse(self.path)
            length = int(self.headers.get("Content-Length") or 0)

            def body():
                obj = json.loads(self.rfile.read(length) or b"{}")
                if not isinstance(obj, dict):
                    raise ValueError("expected a JSON object")
                return obj

            if url.path == "/api/suggest":
                def suggest():
                    obj = body()
                    content = obj["content"]
                    if not isinstance(content, str):
                        raise ValueError("content must be a string")
                    has = docs.suggest(obj["path"], content)
                    self._json(200, {"ok": True, "hasSuggestion": has})
                self._guard(suggest)
            elif url.path == "/api/discard":
                def discard():
                    docs.discard(body()["path"])
                    self._json(200, {"ok": True, "hasSuggestion": False})
                self._guard(discard)
            else:
                self._json(404, {"ok": False, "error": "not found"})

    return Handler


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--docs", default="crates/proseframe/docs")
    parser.add_argument("--home", default="crates/proseframe/README.md")
    parser.add_argument("--suggestions", default="docs/proseframe-docs-suggestions")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--host", default="127.0.0.1")
    args = parser.parse_args()

    resolve = lambda p: p if os.path.isabs(p) else os.path.join(REPO, p)
    docs = Docs(resolve(args.docs), resolve(args.home), resolve(args.suggestions))
    if not os.path.isdir(docs.docs_root):
        sys.exit("docs directory not found: %s" % docs.docs_root)
    if not os.path.isfile(docs.home):
        sys.exit("home page not found: %s" % docs.home)

    server = ThreadingHTTPServer((args.host, args.port), make_handler(docs))
    print("Docs preview on http://%s:%d/" % (args.host, args.port))
    print("  docs:        %s" % docs.docs_root)
    print("  home:        %s" % docs.home)
    print("  suggestions: %s" % docs.suggestions_root)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
