#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Require an editor protocol bump for changes to its Rust wire surface."""

import argparse
import re
import subprocess
import sys
from pathlib import Path


LSP = "crates/vlie-lsp/src/"
SERVICE = "crates/vlie-service/src/"
VERSION = re.compile(r"pub const EDITOR_PROTOCOL: u32 = (\d+);")
CUSTOM = re.compile(r"Lsp(?:Request|Notification)Method::Custom\(")

# Besides the files defining custom methods, these ranges own the other
# wire contracts, including the transitive types of command arguments.
RANGES = {
    LSP + "protocol.rs": [("pub const CUSTOM_REQUESTS", "#[cfg(test)]")],
    LSP + "sync.rs": [("pub(crate) struct SyncStatusNotification", "impl Syncs")],
    LSP + "commands.rs": [("static COMMANDS", "#[cfg(test)]")],
    LSP + "workspace/settings.rs": [("pub enum SyncMode", "pub(super) struct SettingsArrived")],
    LSP + "protocol/initialization.rs": [("pub(crate) struct Options", "#[cfg(test)]")],
    LSP + "server.rs": [("crate::protocol::initialization::Options::read", "let mut capabilities")],
    LSP + "uri.rs": [("pub const LIBRARY_SCHEME", "const DIAGNOSTIC_DOCS"),
                     ("fn escape_into", "#[cfg(test)]")],
    LSP + "completion.rs": [("let accepted =", "let stub =")],
    LSP + "actions.rs": [("fn kind_name", "fn wanted"),
                         ("pub const APPLY_ACTION", "struct ActionEdit"),
                         ("Delivery::Command => {", "Delivery::Eager => {")],
    # Target enumeration is an internal query. Guard the command name,
    # serialized location conversion, count and argument mapping.
    LSP + "lenses.rs": [("pub const SHOW_REFERENCES", "let locations: Vec<Value> ="),
                        ("match cx.range(", "fn resolves_commands")],
    LSP + "recency.rs": [("pub const ACCEPTED", "pub struct Recency")],
    LSP + "resolve.rs": [("const VERSION", "#[cfg(test)]")],
    SERVICE + "symbol.rs": [("pub struct SymbolId", "impl SymbolId")],
    SERVICE + "fixes.rs": [("pub enum ActionKind", "impl ActionKind"),
                          ("pub trait FixProvider", "fn codes"),
                          ("static PROVIDERS", "\n];"),
                          ("impl FixProvider for OrganizeImports", "fn languages"),
                          ("impl FixProvider for FixAll", "fn languages"),
                          ("pub enum FixData", "impl FixData"),
                          ("pub struct ActionAnchor", "impl ActionAnchor")],
    SERVICE + "fixes/registry.rs": [("pub fn offered_kinds", "pub fn code_actions")],
    SERVICE + "add_override.rs": [("impl FixProvider for AddOverride", "fn languages")],
    SERVICE + "lenses.rs": [("pub enum LensKind", "pub struct Lens")],
}


def git(*args):
    return subprocess.check_output(["git", *args], text=True)


def normalize(source):
    # Ignore comment-only lines and formatting, keeping string contents.
    return re.sub(r'\s+|"(?:\\.|[^"\\])*"',
                  lambda token: token[0] if token[0].startswith('"') else "",
                  re.sub(r"(?m)^\s*//[^\n]*", "", source))


def surface(files):
    result = {}
    methods = []
    for path, source in files.items():
        source = source.split("\n#[cfg(test)]", 1)[0]
        methods.extend((path, method) for method in re.findall(
            r'Lsp(?:Request|Notification)Method::Custom\(\s*("[^"\n]+")', source
        ))
        if CUSTOM.search(source) and path not in RANGES:
            # Include serde declarations and the wire-facing implementation.
            result[path] = normalize(VERSION.sub("", source))
        elif path in RANGES:
            ranges = []
            for start, end in RANGES[path]:
                index = source.find(start)
                if index == -1:
                    ranges.append(None)
                    continue
                stop = source.find(end, index + len(start))
                if stop == -1:
                    stop = len(source)
                if re.match(r"pub(?:\([^)]*\))? (?:struct|enum) ", start):
                    # The declaration's adjacent derives and serde attributes
                    # describe its wire shape as much as the fields do.
                    index = source.rfind("\n\n", 0, index) + 2
                ranges.append(normalize(VERSION.sub("", source[index:stop])))
            result[path] = ranges
    result["custom method declarations"] = sorted(methods)
    return result


def check(base, current):
    old = VERSION.search(base.get(LSP + "protocol.rs", ""))
    new = VERSION.search(current[LSP + "protocol.rs"])
    if not new or int(new[1]) < 1:
        raise ValueError("Missing positive editor protocol version")
    if not old:
        return  # Introduction of the protocol.
    if int(new[1]) < int(old[1]):
        raise ValueError("Editor protocol version decreased")
    previous, candidate = surface(base), surface(current)
    changed = sorted(path for path in previous.keys() | candidate.keys()
                     if previous.get(path) != candidate.get(path))
    if changed and int(new[1]) == int(old[1]):
        raise ValueError("Raise EDITOR_PROTOCOL for custom surface changes in:\n"
                         + "\n".join(changed))


def files_at(ref):
    paths = git("ls-tree", "-r", "--name-only", ref, LSP, SERVICE).splitlines()
    return {path: git("show", f"{ref}:{path}") for path in paths
            if path.endswith(".rs") and (path.startswith(LSP) or path in RANGES)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", required=True, help="Git revision before the change")
    args = parser.parse_args()
    paths = list(Path(LSP).rglob("*.rs")) + [Path(path) for path in RANGES if path.startswith(SERVICE)]
    current = {path.as_posix(): path.read_text() for path in paths if path.is_file()}
    try:
        check(files_at(args.base), current)
    except ValueError as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
