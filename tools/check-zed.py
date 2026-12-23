#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check the Zed extension against the pins and the server version.

    tools/check-zed.py [--root <repository>]

Fails when a grammar's `repository` or `commit` in `editors/zed/extension.toml`
differs from `grammars/tree-sitter/pins.toml`, when the pins and the extension
name different grammars, or when the extension's version in `extension.toml`,
`Cargo.toml` or `Cargo.lock` differs from the server's workspace version.
"""

import argparse
import sys
import tomllib
from pathlib import Path


def load(path):
    with path.open("rb") as file:
        return tomllib.load(file)


def problems(root):
    """Every way the extension disagrees with the pins and the server version."""
    found = []
    zed = root / "editors" / "zed"
    extension = load(zed / "extension.toml")
    pins = load(root / "grammars" / "tree-sitter" / "pins.toml")["grammars"]
    grammars = extension.get("grammars", {})

    for name in sorted(set(pins) | set(grammars)):
        if name not in grammars:
            found.append(f"extension.toml has no [grammars.{name}] for a pinned grammar")
        elif name not in pins:
            found.append(f"extension.toml's [grammars.{name}] has no pin in pins.toml")
        else:
            for key in ("repository", "commit"):
                if grammars[name].get(key) != pins[name][key]:
                    found.append(
                        f"[grammars.{name}] {key} is {grammars[name].get(key)!r} in "
                        f"extension.toml but {pins[name][key]!r} in pins.toml"
                    )

    lock = load(zed / "Cargo.lock")["package"]
    locked = next((p["version"] for p in lock if p["name"] == "vlie-zed"), None)

    server = load(root / "Cargo.toml")["workspace"]["package"]["version"]
    versions = {
        "editors/zed/extension.toml": extension.get("version"),
        "editors/zed/Cargo.toml": load(zed / "Cargo.toml")["package"]["version"],
        "editors/zed/Cargo.lock": locked,
    }
    for path, version in versions.items():
        if version != server:
            found.append(f"{path} version is {version!r}, the server's is {server!r}")
    return found


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    found = problems(parser.parse_args(argv).root)
    for message in found:
        print(f"error: {message}", file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
