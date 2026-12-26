#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Prepare a release or print its reviewed notes."""

import argparse
import datetime as dt
import json
import re
import subprocess
from pathlib import Path

from release_version import check_numeric_reuse, parse_version, tagged_versions


ROOT = Path(__file__).resolve().parents[1]
CHANGELOG = ROOT / "CHANGELOG.md"
BUMP_COMPONENT = {"patch": 2, "minor": 1, "major": 0}
SECTIONS = ("Breaking", "Added", "Changed", "Deprecated", "Removed", "Fixed", "Security")
COMMIT = re.compile(r"(feat|fix|perf|docs|refactor|test|build|ci|chore)\([^)]+\)(!)?: (.+)")


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def notes(changelog, version):
    heading = re.compile(rf"^## (?:\[{re.escape(version)}\]|{re.escape(version)})(?: - [\d-]+)?$", re.M)
    match = heading.search(changelog)
    if not match:
        raise ValueError(f"CHANGELOG.md has no release section for {version}")
    body = changelog[match.end() :].split("\n## ", 1)[0].strip()
    if not body:
        raise ValueError(f"CHANGELOG.md has an empty release section for {version}")
    return body


def verification(tag, repo, run_url):
    """The notes section that links a release to its attestations and shows how to verify it."""
    return (
        "### Verify this release\n\n"
        f"Every archive and VSIX has a CycloneDX SBOM (`.cdx.json`) and signed attestations "
        f"from [this workflow run]({run_url}), listed at "
        f"https://github.com/{repo}/attestations.\n\n"
        "Verify one download (GitHub CLI 2.68 or later):\n\n"
        f"```sh\ngh attestation verify <asset> --repo {repo} --source-ref refs/tags/{tag}\n```\n\n"
        "Verify every asset, its checksum and its SBOM from a directory holding all of them "
        "and `SHA256SUMS`:\n\n"
        f"```sh\ntools/verify-release.sh {tag} <directory> {repo}\n```"
    )


def select_version(base, bump, explicit, channel):
    if explicit is None:
        if (bump == "major" and base.prerelease) or (bump == "minor" and base.stage == "pre-alpha"):
            raise ValueError(f"Select the next stage explicitly with --version after {base.full}")
        component = BUMP_COMPONENT[bump]
        numbers = base.numbers[:component] + (base.numbers[component] + 1,) + (0,) * (2 - component)
        text = ".".join(map(str, numbers))
        suffix = base.suffix
        if bump == "patch" and base.full in {"0.0.0", "0.0.1"}:
            suffix = "pre-alpha"
        explicit = f"{text}-{suffix}" if suffix else text
    version = parse_version(explicit)
    if version.numbers <= base.numbers:
        raise ValueError(f"Release version {version.full} must be greater than {base.full}")
    starts_pre_alpha = base.full in {"0.0.0", "0.0.1"} and version.suffix == "pre-alpha"
    if (
        version.numbers[:2] == base.numbers[:2]
        and version.suffix != base.suffix
        and not starts_pre_alpha
    ):
        raise ValueError(f"Release version {version.full} must retain the stage of {base.full}")
    expected = "pre-release" if version.prerelease else "release"
    if channel is not None and channel != expected:
        raise ValueError(f"Version {version.full} requires the {expected} channel, got {channel}")
    return version


def draft(previous_tag, existing):
    if not previous_tag:
        return existing.strip()
    entries = dict.fromkeys(SECTIONS)
    for section in entries:
        entries[section] = []
    for record in git("log", "--first-parent", "--format=%s%x00%b%x1e", f"{previous_tag}..HEAD").split("\x1e"):
        subject, _, body = record.strip().partition("\0")
        match = COMMIT.fullmatch(subject)
        if not match:
            continue
        kind, breaking, description = match.groups()
        breaking = breaking or re.search(r"^BREAKING[ -]CHANGE:", body, re.M)
        if not breaking and kind not in {"feat", "fix", "perf"}:
            continue
        refs = re.findall(r"#\d+", "\n".join(line for line in body.splitlines() if line.startswith("Refs: ")))
        if refs and any(ref in existing for ref in refs):
            continue
        description = re.sub(r" \(#\d+\)$", "", description)
        links = f" ({', '.join(dict.fromkeys(refs))})" if refs else ""
        section = "Breaking" if breaking else "Changed" if kind == "perf" else {"feat": "Added", "fix": "Fixed"}[kind]
        entries[section].append(f"- {description[0].upper()}{description[1:]}{links}")
    parts = re.split(r"^### (" + "|".join(SECTIONS) + r")\s*$", existing.strip(), flags=re.M)
    for section, text in zip(parts[1::2], parts[2::2]):
        if text.strip():
            entries[section].insert(0, text.strip())
    return "\n\n".join(filter(None, [parts[0].strip()] + [
        f"### {section}\n\n" + "\n".join(items) for section, items in entries.items() if items
    ]))


def update_skill_version(path, text, version):
    match = re.match(r"^(---\r?\n)(.*?\r?\n)(---(?:\r?\n|$))", text, re.S)
    if not match:
        raise ValueError(f"{path} has no YAML frontmatter")
    frontmatter, count = re.subn(
        r"(?m)^(vlie-skill-version:)[ \t]*[^\r\n]*$",
        rf"\g<1> {version}",
        match.group(2),
        count=1,
    )
    if count != 1:
        raise ValueError(f"{path} has no vlie-skill-version in frontmatter")
    return f"{match.group(1)}{frontmatter}{match.group(3)}{text[match.end():]}"


def prepare(apply, bump, explicit, channel):
    versions = list(tagged_versions(git("tag", "--list", "v*").splitlines()))
    latest = max(versions, key=lambda version: version.order, default=None)
    if explicit is not None:
        check_numeric_reuse(parse_version(explicit), versions)
    selected = select_version(latest or parse_version("0.0.0"), bump, explicit, channel)
    version = selected.full
    previous = f"v{latest.full}" if latest is not None else ""
    if previous:
        subprocess.run(["git", "merge-base", "--is-ancestor", previous, "HEAD"], cwd=ROOT, check=True)
    original = CHANGELOG.read_text()
    prefix, marker, rest = original.partition("## [Unreleased]")
    if not marker:
        raise ValueError("CHANGELOG.md has no Unreleased heading")
    current, separator, history = rest.partition("\n## ")
    if re.search(rf"^## \[{re.escape(version)}\]", original, re.M):
        raise ValueError(f"CHANGELOG.md already has a section for {version}")
    proposed = draft(previous, current)
    if not proposed:
        raise ValueError(f"No user-facing changes found for {version}")
    today = dt.datetime.now(dt.timezone.utc).date()
    entry = f"## [{version}] - {today}\n\n{proposed}"
    if not apply:
        print(entry)
        return
    if subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT).strip():
        raise ValueError("Prepare release changes from a clean working tree")
    manifests = [
        "editors/vscode/package.json",
        "editors/vscode/package-lock.json",
        "editors/vim/coc-vlie/package.json",
        "editors/vim/coc-vlie/package-lock.json",
        "editors/sublime/package.json",
        "grammars/package.json",
        "grammars/package-lock.json",
    ]
    updated = {}
    for name in manifests:
        path = ROOT / name
        text = path.read_text()
        data = json.loads(text)
        manifest_version = selected.numeric if name.startswith("editors/vscode/") else version
        old = data["version"]
        replacements = 2 if data.get("packages", {}).get("", {}).get("version") == old else 1
        updated[path] = re.sub(rf'("version": "){re.escape(old)}(")', rf"\g<1>{manifest_version}\2", text, count=replacements)
        if name == "editors/vscode/package.json":
            updated[path] = re.sub(
                r'("vlieVersion": ")[^"]+(")', rf"\g<1>{version}\2", updated[path], count=1
            )
            description = data["description"].split(" Vlie version ", 1)[0]
            updated[path] = updated[path].replace(
                json.dumps(data["description"]),
                json.dumps(f"{description} Vlie version {version}."),
                1,
            )
    cargo = ROOT / "Cargo.toml"
    updated[cargo] = re.sub(
        r'(\[workspace\.package\]\n[^\[]*?\bversion = ")[^"]+(")',
        rf"\g<1>{version}\2", cargo.read_text(), count=1,
    )
    for name, pattern in (
        ("editors/zed/extension.toml", r'(?m)^(version = ")[^"]+(")'),
        ("editors/zed/Cargo.toml", r'(?m)^(version = ")[^"]+(")'),
        ("editors/zed/Cargo.lock", r'(name = "vlie-zed"\nversion = ")[^"]+(")'),
    ):
        path = ROOT / name
        updated[path] = re.sub(pattern, rf"\g<1>{version}\2", path.read_text(), count=1)
    plugin = ROOT / "editors/neovim/lua/vlie/version.lua"
    updated[plugin] = re.sub(r"(?m)^(return ')[^']+(')", rf"\g<1>{version}\2", plugin.read_text(), count=1)
    skills = sorted((ROOT / "skills").glob("*/SKILL.md"))
    if not skills:
        raise ValueError("No skills/*/SKILL.md files found")
    for path in skills:
        updated[path] = update_skill_version(path.relative_to(ROOT), path.read_text(), version)
    updated[CHANGELOG] = f"{prefix}{marker}\n\n{entry}\n{separator}{history}".rstrip() + "\n"
    for path, text in updated.items():
        path.write_text(text)
    subprocess.run(["cargo", "update", "--workspace", "--offline"], cwd=ROOT, check=True)
    print(f"Prepared {version}. Review the changelog and manifests before tagging.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subcommands = parser.add_subparsers(dest="command", required=True)
    preparation = subcommands.add_parser("prepare")
    preparation.add_argument("--apply", action="store_true")
    preparation.add_argument("--next", choices=BUMP_COMPONENT, default="patch", help="version component to increment")
    preparation.add_argument("--version", metavar="X.Y.Z[-STAGE]", help="explicit version, overriding --next")
    preparation.add_argument("--channel", choices=("pre-release", "release"), help="expected channel of the version")
    subcommands.add_parser("notes").add_argument("version")
    verify = subcommands.add_parser("verification")
    for name in ("tag", "repo", "run_url"):
        verify.add_argument(name)
    args = parser.parse_args()
    try:
        if args.command == "prepare":
            prepare(args.apply, args.next, args.version, args.channel)
        elif args.command == "verification":
            print(verification(args.tag, args.repo, args.run_url))
        else:
            parse_version(args.version)
            print(notes(CHANGELOG.read_text(), args.version))
    except (ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"release: {error}\n")


if __name__ == "__main__":
    main()
