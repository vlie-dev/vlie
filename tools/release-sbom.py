#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Write CycloneDX 1.5 inventories for the shipped server and VSIX content."""

import argparse
import base64
import json
import re
import subprocess
import sys
import uuid
from pathlib import Path
from urllib.parse import quote

ROOT = Path(__file__).resolve().parents[1]
SPEC_VERSION = "1.5"


def purl(kind, name, version):
    if kind == "npm" and name.startswith("@"):
        scope, _, rest = name.partition("/")
        return f"pkg:npm/{quote(scope)}/{quote(rest)}@{version}"
    return f"pkg:{kind}/{quote(name)}@{version}"


def licenses(expression):
    if not expression:
        return []
    return [{"expression": expression.replace("/", " OR ")}]


def component(kind, name, version, license_expression):
    entry = {
        "type": "library",
        "bom-ref": purl(kind, name, version),
        "name": name,
        "version": version,
        "purl": purl(kind, name, version),
        "scope": "required",
    }
    found = licenses(license_expression)
    if found:
        entry["licenses"] = found
    return entry


def document(subject, version, components, dependencies):
    unique = {entry["bom-ref"]: entry for entry in components}
    bom = {
        "bomFormat": "CycloneDX",
        "specVersion": SPEC_VERSION,
        "version": 1,
        "metadata": {
            "component": {
                "type": "application",
                "bom-ref": f"pkg:generic/{quote(subject)}@{version}",
                "name": subject,
                "version": version,
            },
            "tools": {"components": [{"type": "application", "name": "release-sbom.py"}]},
        },
        "components": [unique[ref] for ref in sorted(unique)],
        "dependencies": sorted(dependencies, key=lambda entry: entry["ref"]),
    }
    return with_serial(bom)


def with_serial(bom):
    """Number the inventory from its content, so equal builds write equal files.

    `actions/attest` rejects an inventory with no serial number.
    """
    content = {key: value for key, value in bom.items() if key != "serialNumber"}
    digest = uuid.uuid5(uuid.NAMESPACE_URL, json.dumps(content, sort_keys=True))
    return {**content, "serialNumber": f"urn:uuid:{digest}"}


def server(metadata, target_resolve, version, linked=None):
    """Inventory the packages the binary pair links: its normal dependency closure.

    `linked` is the set of (name, version) pairs `cargo tree -p vlied` resolves; cargo metadata
    unifies features across the whole workspace, so it alone overstates the closure.
    """
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in target_resolve["nodes"]}
    roots = [package["id"] for package in metadata["packages"] if package["name"] in {"vlie", "vlied"}]
    if len(roots) != 2:
        raise ValueError("the server inventory requires the vlie and vlied workspace packages")
    seen, order, work = set(roots), [], list(roots)
    while work:
        current = work.pop()
        order.append(current)
        for dep in nodes[current]["deps"]:
            normal = any(kind["kind"] is None for kind in dep["dep_kinds"])
            known = linked is None or (
                (packages[dep["pkg"]]["name"], packages[dep["pkg"]]["version"]) in linked
            )
            if normal and known and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                work.append(dep["pkg"])
    refs = {}
    components = []
    for pkg_id in order:
        package = packages[pkg_id]
        entry = component("cargo", package["name"], package["version"], package.get("license"))
        if package.get("source") is None:
            entry["properties"] = [{"name": "vlie:source", "value": "workspace"}]
        refs[pkg_id] = entry["bom-ref"]
        components.append(entry)
    dependencies = [
        {
            "ref": refs[pkg_id],
            "dependsOn": sorted(
                refs[dep["pkg"]]
                for dep in nodes[pkg_id]["deps"]
                if dep["pkg"] in refs and any(kind["kind"] is None for kind in dep["dep_kinds"])
            ),
        }
        for pkg_id in order
    ]
    dependencies.append({
        "ref": f"pkg:generic/vlie@{version}",
        "dependsOn": sorted(refs[root] for root in roots),
    })
    return document("vlie", version, components, dependencies)


def with_lock_checksums(bom, lock_text):
    """Attach the registry checksums recorded in Cargo.lock to the crates they name."""
    for block in lock_text.split("[[package]]")[1:]:
        fields = dict(re.findall(r'^(name|version|checksum) = "([^"]+)"', block, re.M))
        if "checksum" not in fields:
            continue
        ref = purl("cargo", fields["name"], fields["version"])
        for entry in bom["components"]:
            if entry["bom-ref"] == ref:
                entry["hashes"] = [{"alg": "SHA-256", "content": fields["checksum"]}]
    return with_serial(bom)


def npm_components(lock):
    """The production packages in a package-lock.json, keyed by install path."""
    out = []
    for path, package in lock["packages"].items():
        if not path or package.get("dev") or package.get("devOptional") or package.get("optional"):
            continue
        name = path.rsplit("node_modules/", 1)[-1]
        entry = component("npm", name, package["version"], package.get("license"))
        integrity = package.get("integrity", "")
        if integrity.startswith("sha512-"):
            digest = base64.b64decode(integrity[len("sha512-") :]).hex()
            entry["hashes"] = [{"alg": "SHA-512", "content": digest}]
        out.append(entry)
    return out


def vsix(server_bom, lock, version, platform):
    """The extension's bundled npm packages plus everything the bundled server links."""
    subject = f"vlie-vscode-{platform}"
    server_ref = server_bom["metadata"]["component"]["bom-ref"]
    npm = npm_components(lock)
    server_entry = {
        "type": "application",
        "bom-ref": server_ref,
        "name": "vlie",
        "version": version,
    }
    components = [server_entry, *server_bom["components"], *npm]
    dependencies = list(server_bom["dependencies"])
    extension_ref = f"pkg:generic/{quote(subject)}@{version}"
    dependencies.append(
        {"ref": extension_ref, "dependsOn": sorted([server_ref, *(entry["bom-ref"] for entry in npm)])}
    )
    return document(subject, version, components, dependencies)


def write(bom, out):
    Path(out).write_text(json.dumps(bom, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def cargo_metadata(target):
    # The output is UTF-8 whatever the host's locale codec is, so it is parsed as bytes.
    raw = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target],
        cwd=ROOT,
    )
    return json.loads(raw.decode("utf-8"))


def parse_tree(text):
    """The (name, version) pairs in `cargo tree --prefix none --format {p}` output."""
    return {match.groups() for match in re.finditer(r"^(\S+) v(\S+)", text, re.M)}


def cargo_linked(target):
    raw = subprocess.check_output(
        ["cargo", "tree", "--locked", "-p", "vlied", "-e", "normal", "--target", target,
         "--prefix", "none", "--format", "{p}"],
        cwd=ROOT,
    )
    return parse_tree(raw.decode("utf-8"))


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    srv = sub.add_parser("server", help="inventory the server binary for one Rust target")
    srv.add_argument("--target", required=True)
    srv.add_argument("--version", required=True)
    srv.add_argument("--out", required=True)
    ext = sub.add_parser("vsix", help="inventory one platform VSIX")
    ext.add_argument("--server-sbom", required=True)
    ext.add_argument("--package-lock", default=str(ROOT / "editors/vscode/package-lock.json"))
    ext.add_argument("--platform", required=True)
    ext.add_argument("--version", required=True)
    ext.add_argument("--out", required=True)
    args = parser.parse_args(argv)
    if args.command == "server":
        metadata = cargo_metadata(args.target)
        bom = server(metadata, metadata["resolve"], args.version, linked=cargo_linked(args.target))
        bom = with_lock_checksums(bom, (ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    else:
        server_bom = json.loads(Path(args.server_sbom).read_text(encoding="utf-8"))
        lock = json.loads(Path(args.package_lock).read_text(encoding="utf-8"))
        bom = vsix(server_bom, lock, args.version, args.platform)
    write(bom, args.out)
    print(f"{args.out}: {len(bom['components'])} components")


if __name__ == "__main__":
    main(sys.argv[1:])
