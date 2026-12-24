# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check squash text, contributor sign-offs, and verified Dependabot updates."""

import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import urlencode

SUBJECT = re.compile(
    r"(?:feat|fix|perf|docs|refactor|test|chore|build|ci)"
    r"\([a-z0-9][a-z0-9-]*\)!?: \S.+"
)
REFS = re.compile(r"Refs: (#\d+(?:, #\d+)*)")
CLOSES = re.compile(r"Closes (#\d+)")
SIGNOFF = re.compile(r"Signed-off-by: .+ <([^<>]+)>", re.IGNORECASE)
DEPENDABOT = "dependabot[bot]"
WORKFLOW_FILE = re.compile(r"\.github/workflows/[^/]+\.ya?ml")
DEPENDENCY_FILE = re.compile(
    r"(?:Cargo\.(?:toml|lock)|fuzz/Cargo\.(?:toml|lock)|crates/[^/]+/Cargo\.toml|"
    r"(?:editors/(?:vscode|sublime|vim/coc-vlie)|grammars)/package(?:-lock)?\.json|"
    r"editors/vscode/test/e2e/maven/pom\.xml)"
)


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


def is_dependabot(pr):
    user = pr.get("user") or {}
    return user.get("login") == DEPENDABOT and user.get("type") == "Bot"


def github_api(endpoint, *, paginate=False, payload=None):
    command = ["gh", "api", "--method", "PATCH" if payload is not None else "GET", endpoint]
    if paginate:
        command.extend(("--paginate", "--slurp"))
    if payload is not None:
        command.extend(("--input", "-"))
    result = subprocess.run(
        command,
        input=json.dumps(payload) if payload is not None else None,
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode:
        raise ValueError(f"GitHub API request failed for {endpoint}: {result.stderr.strip()}")
    value = json.loads(result.stdout)
    return [entry for page in value for entry in page] if paginate else value


def bot_scope(pr, repository, commits, files):
    head, base = pr["head"], pr["base"]
    if (
        not is_dependabot(pr)
        or pr["state"] != "open"
        or base["ref"] != "main"
        or any((ref.get("repo") or {}).get("full_name") != repository for ref in (head, base))
    ):
        raise ValueError("Expected an open Dependabot PR from this repository targeting main.")
    if not commits or len(commits) != pr["commits"] or commits[-1]["sha"] != head["sha"]:
        raise ValueError("Dependabot commit listing does not match the reviewed head.")
    for item in commits:
        verification = item["commit"]["verification"]
        if (
            (item.get("author") or {}).get("login") != DEPENDABOT
            or (item.get("committer") or {}).get("login") != "web-flow"
            or not verification["verified"]
        ):
            raise ValueError("Every Dependabot commit must be verified and signed by GitHub.")
    if not files or len(files) != pr["changed_files"]:
        raise ValueError("Dependabot file listing is incomplete.")
    paths = []
    for item in files:
        path = item["filename"]
        if item["status"] != "modified" or not (
            DEPENDENCY_FILE.fullmatch(path) or WORKFLOW_FILE.fullmatch(path)
        ):
            raise ValueError(f"{path} is outside the supported dependency and workflow changes.")
        paths.append(path)
    return paths


def read_dependabot(endpoint, repository, expected_head=None):
    pr = github_api(endpoint)
    if expected_head is not None and pr["head"]["sha"] != expected_head:
        raise ValueError("Dependabot PR head changed. Check the latest revision.")
    commits = github_api(f"{endpoint}/commits?per_page=100", paginate=True)
    files = github_api(f"{endpoint}/files?per_page=100", paginate=True)
    return pr, bot_scope(pr, repository, commits, files)


def bot_message(number, paths):
    component = "VS Code " if all(path.startswith("editors/vscode/") for path in paths) else ""
    if all(WORKFLOW_FILE.fullmatch(path) for path in paths):
        component = "GitHub Actions "
    return {
        "title": f"build(deps): update {component}dependencies",
        "body": f"Apply the verified Dependabot update to keep repository dependencies current.\n\nRefs: #{number}",
    }


def normalize_dependabot(event, repository):
    prefix = f"repos/{repository}/pulls"
    run = event.get("workflow_run")
    if run is None:
        number = int(event["inputs"]["pull_request"])
        expected_head = None
    else:
        owner = repository.split("/", 1)[0]
        query = urlencode({"state": "open", "head": f"{owner}:{run['head_branch']}", "per_page": 100})
        expected_head = run["head_sha"]
        matches = [
            pr for pr in github_api(f"{prefix}?{query}", paginate=True)
            if is_dependabot(pr) and pr["head"]["sha"] == expected_head
        ]
        if not matches:
            print("No open Dependabot PR matches this CI run.")
            return
        if len(matches) != 1:
            raise ValueError("Expected one Dependabot PR for the CI run.")
        number = matches[0]["number"]
    endpoint = f"{prefix}/{number}"
    pr, paths = read_dependabot(endpoint, repository, expected_head)
    if check_message(pr["title"], pr.get("body") or "", number):
        github_api(endpoint, payload=bot_message(number, paths))
        print(f"Prepared squash text for Dependabot PR #{number}.")
    else:
        print(f"Dependabot PR #{number} already has valid squash text.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--normalize-dependabot", action="store_true")
    args = parser.parse_args()
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    try:
        if args.normalize_dependabot:
            normalize_dependabot(event, os.environ["GITHUB_REPOSITORY"])
            return 0
        pr = event["pull_request"]
        if is_dependabot(pr):
            repository = os.environ["GITHUB_REPOSITORY"]
            endpoint = f"repos/{repository}/pulls/{pr['number']}"
            pr, _paths = read_dependabot(endpoint, repository, pr["head"]["sha"])
            problems = check_message(pr["title"], pr.get("body") or "", pr["number"])
        else:
            problems = check_message(pr["title"], pr.get("body") or "", pr["number"])
            problems.extend(check_signoffs(pr["base"]["sha"], pr["head"]["sha"]))
    except ValueError as error:
        problems = [str(error)]
    for problem in problems:
        print(f"::error::{problem}", file=sys.stderr)
    return int(bool(problems))


if __name__ == "__main__":
    sys.exit(main())
