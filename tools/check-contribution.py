#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check the pull request text used for squash commits and each author's DCO."""

import json
import os
import re
import subprocess
import sys
from pathlib import Path


SUBJECT = re.compile(
    r"(?:feat|fix|perf|docs|refactor|test|chore|build|ci)"
    r"\([a-z0-9][a-z0-9-]*\)!?: \S.+"
)
REFS = re.compile(r"Refs: (#\d+(?:, #\d+)*)")
CLOSES = re.compile(r"Closes (#\d+)")
SIGNOFF = re.compile(r"Signed-off-by: .+ <([^<>]+)>", re.IGNORECASE)


def check_message(title, body, number):
    problems = []
    if not SUBJECT.fullmatch(title) or title.endswith("."):
        problems.append("Use a Conventional Commit PR title with a scope and no final period.")
    if len(f"{title} (#{number})") > 72:
        problems.append("Keep the squash subject, including the GitHub PR suffix, within 72 characters.")

    refs = set()
    closed = set()
    prose = []
    footer = ""
    for line in body.splitlines():
        line = line.strip()
        if not line:
            continue
        if match := REFS.fullmatch(line):
            refs.update(match[1].split(", "))
        elif match := CLOSES.fullmatch(line):
            closed.add(match[1])
        elif not SIGNOFF.fullmatch(line):
            prose.append(line)
        footer = line
    if not refs or not (REFS.fullmatch(footer) or SIGNOFF.fullmatch(footer)):
        problems.append("End the PR description with a Refs: #N trailer before any DCO sign-off.")
    if not closed.issubset(refs):
        problems.append("List each closed issue in the Refs trailer as well.")
    if not prose or len(" ".join(prose)) > 320:
        problems.append("Write a short squash body of 1–320 characters. Link detailed checks separately.")
    return problems


def check_signoffs(base, head, cwd=None):
    if any(not re.fullmatch(r"[a-f0-9]{40,64}", sha) for sha in (base, head)):
        raise ValueError("Invalid pull request commit ID")
    output = subprocess.check_output(
        ["git", "log", "-z", "--format=%H%x00%ae%x00%B", f"{base}..{head}", "--"],
        text=True,
        cwd=cwd,
    )
    fields = output.removesuffix("\0").split("\0") if output else []
    if not fields or len(fields) % 3:
        raise ValueError("Could not read the pull request commits")
    problems = []
    for sha, email, message in zip(fields[::3], fields[1::3], fields[2::3]):
        trailers = subprocess.run(
            ["git", "interpret-trailers", "--parse"],
            input=message,
            capture_output=True,
            text=True,
            check=True,
        ).stdout
        if not any(
            match[1].lower() == email.lower()
            for line in trailers.splitlines()
            if (match := SIGNOFF.fullmatch(line))
        ):
            problems.append(f"{sha[:12]}: missing Signed-off-by trailer for the commit author.")
    return problems


def main():
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    pr = event["pull_request"]
    problems = check_message(pr["title"], pr.get("body") or "", pr["number"])
    problems.extend(check_signoffs(pr["base"]["sha"], pr["head"]["sha"]))
    for problem in problems:
        print(f"::error::{problem}", file=sys.stderr)
    return int(bool(problems))


if __name__ == "__main__":
    sys.exit(main())
