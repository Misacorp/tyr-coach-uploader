#!/usr/bin/env python3
"""Looks for things that must never be in this public repository.

    python3 scripts/leaks.py              every file and commit there ever was
    python3 scripts/leaks.py FILE...      also these files, such as the .msi

It prints where something is, not what it is, because build logs are public too.
"""

import re
import subprocess
import sys
from pathlib import PurePosixPath

KINDS = {".ico", ".json", ".lock", ".manifest", ".md", ".ps1", ".py", ".rs"}
KINDS |= {".svg", ".toml", ".wxs", ".yml"}
NAMES = {".gitattributes", ".gitignore", "LICENSE", ".githooks/pre-push"}
LARGEST = 200_000

# Fine: made-up names, the user of GitHub's build machines, and one public
# certificate authority whose address is in the list every TLS library carries.
# A recording starts with its mark and a version. The mark alone is our own code.
RULES = {
    "home folder": rb"(?i)(?:/Users/|/home/|\\Users\\)(?!you\b|runner|runneradmin\b)[a-z0-9_]",
    "email address": rb"(?i)[a-z0-9._+-]+@(?!users\.noreply\.github\.com|anthropic\.com"
    rb"|izenpe\.com|(?:[a-z0-9-]+\.)?example\b)[a-z0-9-]+(?:\.[a-z0-9-]+)*\.(?:com|net|org|io|dev|fi|health|me|co)\b",
    "account number of a player": rb"(?<!\d)7656119\d{10}(?!\d)",
    "recording": re.escape(bytes([0x7F, 0xE2, 0xA2, 0x1C])) + rb"[\x01-\x40]\0\0\0",
    "private key": rb"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\\rn]*[A-Za-z0-9+/]{20}",
    "access token": rb"\b(?:gh[pousr]_[A-Za-z0-9]{30}|github_pat_\w{30}|AKIA[A-Z0-9]{16})",
}


def git(*words):
    return subprocess.run(["git", *words], check=True, capture_output=True).stdout


def look(place, data):
    # Windows programs also hold text with two bytes for each letter.
    views = [data, data[::2], data[1::2]] if b"\0" in data else [data]
    return [
        f"{name} in {place}"
        for name, rule in RULES.items()
        if any(re.search(rule, view) for view in views)
    ]


def history():
    found = []
    for line in git("log", "--all", "--format=%h %ae %ce").decode().splitlines():
        commit, *people = line.split(" ")
        for address in people:
            if not re.search(r"(@users\.noreply\.|^noreply@)github\.com$", address):
                found.append(f"email address of the author of {commit}")
    found += look("a commit message", git("log", "--all", "--format=%B"))
    for line in git("rev-list", "--all", "--objects").decode().splitlines():
        name, _, path = line.partition(" ")
        if not path or git("cat-file", "-t", name).strip() != b"blob":
            continue
        data = git("cat-file", "blob", name)
        if path not in NAMES and PurePosixPath(path).suffix not in KINDS:
            found.append(f"unexpected kind of file: {path}")
        if len(data) > LARGEST:
            found.append(f"large file: {path}")
        found += look(path, data)
    return found


def try_rules():
    """A check that finds nothing is only worth something if it can find."""
    at = "@"
    samples = {
        "home folder": "C:\\" + "Users\\" + "someone",
        "email address": "someone" + at + "mail.com",
        "account number of a player": "7656119" + "0" * 10,
        "recording": bytes([0x7F, 0xE2, 0xA2, 0x1C, 7, 0, 0, 0]).decode("latin1"),
        "private key": "-----BEGIN " + "PRIVATE KEY-----\n" + "A" * 40,
        "access token": "ghp" + "_" + "a" * 36,
    }
    assert samples.keys() == RULES.keys()
    for name, text in samples.items():
        assert look("x", text.encode("latin1")) == [f"{name} in x"], name
        if name != "recording":
            assert look("x", b"\0" + text.encode("utf-16-le")), name
    for fine in ["C:\\Users\\runneradmin\\.cargo", "me" + at + "coach.example"]:
        assert not look("x", fine.encode()), fine


try_rules()
found = history()
for path in sys.argv[1:]:
    with open(path, "rb") as file:
        found += look(PurePosixPath(path.replace("\\", "/")).name, file.read())
for item in sorted(set(found)):
    print("LEAK?", item)
if found:
    sys.exit(1)
print("Nothing private found.")
