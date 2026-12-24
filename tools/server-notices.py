#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Generate the server notices for a locked release target."""

import argparse
import json
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SUPPLEMENTS = ROOT / "tools/third-party/server-notices"
# The engine depends on the `vlie` client package, so its graph covers both binaries.
ENGINE_MANIFEST = "crates/vlied/Cargo.toml"
# These standard texts have no dependency-specific copyright field. Separate
# NOTICE and COPYRIGHT files are collected independently.
STANDARD_TEXT = {"Apache-2.0", "BSL-1.0"}
LICENSE_FILE = re.compile(
    r"^(?:LICENSE|LICENCE|COPYING)(?:[-_][a-z0-9_-]+(?:\.\d+[a-z0-9_-]*)*)?(?:\.(?:txt|md|markdown|rst))?$",
    re.IGNORECASE,
)
NOTICE_FILE = re.compile(r"^(NOTICE|COPYRIGHT)([._-]|$)", re.IGNORECASE)


def verify_policy():
    def read(name):
        return tomllib.loads((ROOT / name).read_text(encoding="utf-8"))

    deny = read("deny.toml")["licenses"]
    about = read("about.toml")
    exceptions = {entry["crate"]: set(entry["allow"]) for entry in deny["exceptions"]}
    overrides = {
        crate: set(config["accepted"])
        for crate, config in about.items()
        if isinstance(config, dict) and "accepted" in config
    }
    if set(deny["allow"]) != set(about["accepted"]) or exceptions != overrides:
        raise ValueError("about.toml accepted licenses must match deny.toml")


def cargo(*args):
    return subprocess.check_output(["cargo", *args], cwd=ROOT, encoding="utf-8")


def dependency_notices(targets, fallback):
    metadata = json.loads(cargo("metadata", "--locked", "--format-version", "1"))
    linked = set()
    for target in targets:
        tree = cargo("tree", "--locked", "-p", "vlied", "--target", target, "-e", "normal",
                     "--prefix", "none", "--format", "{p}")
        linked.update(re.findall(r"^(\S+) v(\S+)", tree, re.MULTILINE))

    notices = []
    linked_crates = set()
    workspace_crates = set()
    for package in metadata["packages"]:
        crate = (package["name"], package["version"])
        if crate not in linked:
            continue
        if package["id"] in metadata["workspace_members"]:
            workspace_crates.add(crate)
            continue
        linked_crates.add(crate)
        label = f"{crate[0]} v{crate[1]}"
        directory = Path(package["manifest_path"]).parent
        paths = [
            path for path in directory.rglob("*")
            if (LICENSE_FILE.match(path.name) or NOTICE_FILE.match(path.name)) and path.is_file()
        ]
        if crate in fallback:
            supplement = SUPPLEMENTS / f"{crate[0]}-{crate[1]}.txt"
            if supplement.is_file() and supplement.stat().st_size:
                notices.append((f"{label}/upstream notice", supplement))
            elif not any(LICENSE_FILE.match(path.name) and path.stat().st_size for path in paths):
                raise ValueError(f"missing original license text for {' '.join(crate)}")
        for path in paths:
            notices.append((f"{label}/{path.relative_to(directory).as_posix()}", path))
    return linked_crates, workspace_crates, sorted(notices)


def generate(targets, *, offline=False):
    verify_policy()
    target_options = [option for target in targets for option in ("--target", target)]
    network_options = ["--offline"] if offline else []
    text = cargo(
        "about", "generate", "--locked", "--fail", *network_options, *target_options,
        "--config", "about.toml", "--manifest-path", ENGINE_MANIFEST, "tools/server-notices.hbs",
    )
    fallbacks = re.findall(r"^  SPDX fallback: (\S+) (\S+) (\S+)$", text, re.MULTILINE)
    linked, workspace, notices = dependency_notices(
        targets, {(name, version) for name, version, license_id in fallbacks
                  if license_id not in STANDARD_TEXT},
    )
    text = re.sub(r"^  SPDX fallback: .*\n", "", text, flags=re.MULTILINE)
    covered = set(re.findall(r"^  Crate: (\S+) (\S+)$", text, re.MULTILINE))
    missing = linked - covered
    if missing:
        labels = ", ".join(f"{name} {version}" for name, version in sorted(missing))
        raise ValueError(f"no license text generated for {labels}")

    if workspace:
        names = "\n".join(f"  Crate: {name} {version}" for name, version in sorted(workspace))
        notices.append((f"Apache-2.0 — Vlie workspace crates\n{names}", ROOT / "LICENSE"))

    grammars = ROOT / "grammars"
    third_party = sorted(path for path in (grammars / "third-party").rglob("*") if path.is_file())
    if not third_party:
        raise ValueError("no third-party grammar notices found")
    notices.extend(
        (path.relative_to(ROOT).as_posix(), path)
        for path in [grammars / "NOTICE", *third_party]
    )
    return text + "".join(
        f"\n===============================================================================\n"
        f"{name}\n\n{path.read_text(encoding='utf-8').rstrip()}\n"
        for name, path in notices
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", action="append", required=True, help="Rust target triple")
    parser.add_argument("--offline", action="store_true", help="use installed Cargo dependencies")
    args = parser.parse_args()
    if args.offline:
        os.environ["CARGO_NET_OFFLINE"] = "true"
    try:
        sys.stdout.buffer.write(generate(args.target, offline=args.offline).encode("utf-8"))
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"server notices: {error}")
