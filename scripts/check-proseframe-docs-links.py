#!/usr/bin/env python3
"""Check relative links and GitHub heading anchors in Proseframe's docs."""

from collections import Counter
from pathlib import Path
import re
import subprocess
from urllib.parse import unquote, urlsplit


ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "crates/proseframe/docs"
TRACKED = {
    ROOT / name
    for name in subprocess.check_output(
        ["git", "ls-files", "-z"], cwd=ROOT
    ).decode().split("\0")
    if name
}


def prose(path):
    fence = None
    for number, line in enumerate(path.read_text().splitlines(), 1):
        marker = re.match(r"^\s*(`{3,}|~{3,})", line)
        if marker:
            token = marker[1]
            if fence is None:
                fence = token
            elif token[0] == fence[0] and len(token) >= len(fence):
                fence = None
            continue
        if fence is None:
            yield number, line


def anchors(path):
    result, counts = set(), Counter()
    for _, line in prose(path):
        result.update(re.findall(r'<(?:a|\w+)\b[^>]*(?:id|name)="([^"]+)"', line))
        heading = re.match(r"^#{1,6}\s+(.+?)(?:\s+#+)?$", line)
        if heading:
            title = re.sub(r"\[([^]]+)\]\([^)]*\)", r"\1", heading[1])
            title = re.sub(r"<[^>]*>", "", title)
            slug = re.sub(r"[^\w -]", "", title.lower()).replace(" ", "-")
            result.add(slug if counts[slug] == 0 else f"{slug}-{counts[slug]}")
            counts[slug] += 1
    return result


def main():
    pages = sorted(path for path in TRACKED if path.is_relative_to(DOCS) and path.suffix == ".md")
    errors, checked, cache = [], 0, {}
    for page in pages:
        lines = list(prose(page))
        references = {
            match[1].casefold(): match[2]
            for _, line in lines
            if (match := re.match(r"^\s*\[([^]]+)\]:\s*<?([^\s>]+)>?", line))
        }
        for number, line in lines:
            links = re.findall(r"\]\(<?([^\s)>]+)>?(?:\s+\"[^\"]*\")?\)", line)
            for label, reference in re.findall(r"\[([^]]+)\]\[([^]]*)\]", line):
                key = (reference or label).casefold()
                if key not in references:
                    errors.append(f"{page.relative_to(ROOT)}:{number}: undefined reference {key}")
                else:
                    links.append(references[key])
            for link in links:
                url = urlsplit(link)
                if url.scheme or url.netloc:
                    continue
                checked += 1
                target = (page.parent / unquote(url.path)).resolve() if url.path else page
                location = f"{page.relative_to(ROOT)}:{number}: {link}"
                if not target.is_relative_to(ROOT) or "fixtures/transcripts" in str(target):
                    errors.append(f"{location}: forbidden target")
                elif target not in TRACKED:
                    errors.append(f"{location}: target is not a tracked file")
                elif url.fragment:
                    if target.suffix != ".md":
                        errors.append(f"{location}: cannot check an anchor in a non-Markdown file")
                        continue
                    if target not in cache:
                        cache[target] = anchors(target)
                    if unquote(url.fragment) not in cache[target]:
                        errors.append(f"{location}: missing anchor")
    for error in errors:
        print(error)
    print(f"Checked {checked} relative links across {len(pages)} pages; {len(errors)} errors.")
    return bool(errors)


if __name__ == "__main__":
    raise SystemExit(main())
