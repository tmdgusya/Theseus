#!/usr/bin/env python3
"""Validate the OKF bundle under world/: every page has a type, and every relation and link resolves.

Exits 1 and prints one line per problem if any page fails.
"""
import glob
import os
import re
import sys

import yaml

LINK = re.compile(r"\]\(([^)#:]+?\.(?:md|html|tla))(#[^)]*)?\)")
UNTYPED = ("index.md", "log.md")


def resolves(page_dir, target):
    return os.path.exists(os.path.normpath(os.path.join(page_dir, target)))


def problems(page):
    text = open(page, encoding="utf-8").read()
    page_dir = os.path.dirname(page)
    if text.startswith("---"):
        front = yaml.safe_load(text.split("---")[1]) or {}
        if os.path.basename(page) not in UNTYPED and not front.get("type"):
            yield "notype", page, ""
        for rel in (front.get("theseus") or {}).get("relations") or []:
            if not resolves(page_dir, rel["to"]):
                yield "badrel", page, rel
    for m in LINK.finditer(text):
        if not resolves(page_dir, m.group(1)):
            yield "broken", page, m.group(1)


def main():
    os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
    err = 0
    for page in sorted(glob.glob("world/**/*.md", recursive=True)):
        for kind, where, what in problems(page):
            print(kind, where, what)
            err += 1
    print("errors", err)
    return 1 if err else 0


if __name__ == "__main__":
    sys.exit(main())
