#!/usr/bin/env python3
"""make docs-lint: checks the Markdown documents against the tree.

Three things rot in a specification, and each is checked here:

1. Links. Every relative link points at a file that exists, and every
   "#anchor" names a heading in the file it points at.
2. Section references. "SPEC §6.9", "ARCHITECTURE §11" and "ROADMAP §3"
   name a numbered heading that exists in that document. Code comments and
   make targets cite these numbers, so the scripts, the make files and the
   Rust sources are checked too.
3. Identifiers. "D-07" names a decision in SPEC.md, "V-03" a question in
   ROADMAP.md, "P4" an engine promise in SPEC.md.

Standard library only. Exits 1 when anything is wrong, listing every problem.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

DOCS = {"SPEC": "SPEC.md", "ARCHITECTURE": "ARCHITECTURE.md", "ROADMAP": "ROADMAP.md"}
SKIP_DIRS = {".git", "target", "dist", "node_modules", "build", "build-release", ".gradle", ".claude"}
# CHANGELOG.md is generated from commit messages, which are not ours to fix.
SKIP_FILES = {"CHANGELOG.md"}
CODE_SUFFIXES = {".rs", ".sh", ".mk", ".toml", ".yml", ".yaml", ".awk", ".py", ".swift", ".kt"}

HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
NUMBERED = re.compile(r"^(\d+(?:\.\d+)*)\.?\s")
LINK = re.compile(r"(?<!!)\[[^\]]*\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")
SECTION_REF = re.compile(r"\b(SPEC|ARCHITECTURE|ROADMAP)(?:\.md)?\s+§\s*(\d+(?:\.\d+)*)")
BARE_SECTION_REF = re.compile(r"(?<![A-Za-z.] )§\s*(\d+(?:\.\d+)*)")
DECISION = re.compile(r"\bD-(\d{2})\b")
QUESTION = re.compile(r"\bV-(\d{2})\b")
PROMISE = re.compile(r"\bP([1-9])\b(?![-\w])")


def slug(text: str) -> str:
    """GitHub's anchor for a heading."""
    text = re.sub(r"`([^`]*)`", r"\1", text)
    text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = text.strip().lower()
    text = re.sub(r"[^\w\- ]", "", text, flags=re.UNICODE)
    return text.replace(" ", "-")


def strip_code(lines: list[str]) -> list[str]:
    """Blanks fenced code blocks, so examples are not read as links."""
    out, fenced = [], False
    for line in lines:
        if line.lstrip().startswith("```"):
            fenced = not fenced
            out.append("")
        else:
            out.append("" if fenced else line)
    return out


class Doc:
    def __init__(self, path: Path):
        self.path = path
        self.lines = path.read_text(encoding="utf-8").splitlines()
        self.prose = strip_code(self.lines)
        self.anchors: set[str] = set()
        self.sections: set[str] = set()
        counts: dict[str, int] = {}
        for line in self.prose:
            m = HEADING.match(line)
            if not m:
                continue
            title = m.group(2)
            s = slug(title)
            n = counts.get(s, 0)
            counts[s] = n + 1
            self.anchors.add(s if n == 0 else f"{s}-{n}")
            num = NUMBERED.match(title)
            if num:
                self.sections.add(num.group(1))
        for line in self.lines:
            for m in re.finditer(r"<a\s+(?:id|name)=\"([^\"]+)\"", line):
                self.anchors.add(m.group(1))


def walk(root: Path):
    for path in sorted(root.rglob("*")):
        if any(part in SKIP_DIRS for part in path.relative_to(root).parts):
            continue
        if path.is_file():
            yield path


def main() -> int:
    root = Path(sys.argv[1] if len(sys.argv) > 1 else ".").resolve()
    problems: list[str] = []
    docs: dict[Path, Doc] = {}

    def doc(path: Path) -> Doc | None:
        path = path.resolve()
        if path not in docs:
            if not path.is_file():
                return None
            docs[path] = Doc(path)
        return docs[path]

    def report(path: Path, lineno: int, message: str) -> None:
        problems.append(f"{path.relative_to(root)}:{lineno}: {message}")

    numbered = {name: doc(root / file) for name, file in DOCS.items()}
    spec, roadmap = numbered["SPEC"], numbered["ROADMAP"]
    spec_text = "\n".join(spec.lines) if spec else ""
    roadmap_text = "\n".join(roadmap.lines) if roadmap else ""
    decisions = set(re.findall(r"^\|\s*\**D-(\d{2})\**\s*\|", spec_text, flags=re.M))
    questions = set(re.findall(r"^\|\s*\**V-(\d{2})\**\s*\|", roadmap_text, flags=re.M))
    promises = set(re.findall(r"^\|\s*\**P([1-9])\**\s*\|", spec_text, flags=re.M))

    def check_refs(path: Path, lines: list[str], own: str | None) -> None:
        for i, line in enumerate(lines, 1):
            for m in SECTION_REF.finditer(line):
                target = numbered.get(m.group(1))
                if target is None:
                    report(path, i, f"{m.group(1)}.md does not exist")
                elif m.group(2) not in target.sections:
                    report(path, i, f"{m.group(1)} §{m.group(2)} is not a section of {DOCS[m.group(1)]}")
            if own:
                # A bare "§6.9" inside one of the three documents means itself.
                cleaned = SECTION_REF.sub("", line)
                for m in BARE_SECTION_REF.finditer(cleaned):
                    if m.group(1) not in numbered[own].sections:
                        report(path, i, f"§{m.group(1)} is not a section of {DOCS[own]}")
            for m in DECISION.finditer(line):
                if decisions and m.group(1) not in decisions:
                    report(path, i, f"D-{m.group(1)} is not a decision in SPEC.md")
            for m in QUESTION.finditer(line):
                if questions and m.group(1) not in questions:
                    report(path, i, f"V-{m.group(1)} is not a question in ROADMAP.md")
            if own or path.suffix == ".md":
                for m in PROMISE.finditer(line):
                    if promises and m.group(1) not in promises:
                        report(path, i, f"P{m.group(1)} is not an engine promise in SPEC.md")

    md_count = 0
    for path in walk(root):
        if path.name in SKIP_FILES:
            continue
        if path.suffix == ".md":
            d = doc(path)
            assert d is not None
            md_count += 1
            own = next((n for n, f in DOCS.items() if path == (root / f).resolve()), None)
            for i, line in enumerate(d.prose, 1):
                for m in LINK.finditer(line):
                    target = m.group(1)
                    if re.match(r"^[a-z][a-z0-9+.-]*:", target):
                        continue  # http:, https:, mailto:, ferry:
                    file_part, _, anchor = target.partition("#")
                    dest = path if not file_part else (path.parent / file_part)
                    if not dest.exists():
                        report(path, i, f"link to {target}: no such file")
                        continue
                    if anchor and dest.suffix == ".md":
                        dd = doc(dest)
                        if dd and anchor.lower() not in dd.anchors:
                            report(path, i, f"link to {target}: no heading with that anchor")
            check_refs(path, d.prose, own)
        elif path.suffix in CODE_SUFFIXES or path.name == "Makefile":
            if path.name == "check-docs.py":
                continue
            try:
                lines = path.read_text(encoding="utf-8").splitlines()
            except UnicodeDecodeError:
                continue
            check_refs(path, lines, None)

    if problems:
        print("\n".join(problems), file=sys.stderr)
        print(f"\n{len(problems)} problem(s) in the documents.", file=sys.stderr)
        return 1
    print(
        f"{md_count} Markdown files: links, anchors and section references are sound "
        f"({len(decisions)} decisions, {len(questions)} open questions, {len(promises)} promises)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
