# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Run the headless Neovim specs, the server ones against a built `vlie`.

`VLIE_TEST_NVIM` names the Neovim to test, `VLIE_TEST_BINARY` the `vlie`
(default: the workspace's debug or release build). A missing tool skips its
tests, unless `VLIE_TEST_REQUIRE` is set, as in CI.
"""

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[1]
REPOSITORY = ROOT.parents[1]
NVIM = os.environ.get("VLIE_TEST_NVIM") or shutil.which("nvim")
REQUIRED = os.environ.get("VLIE_TEST_REQUIRE")


def server():
    if binary := os.environ.get("VLIE_TEST_BINARY"):
        return Path(binary).resolve()
    name = "vlie.exe" if os.name == "nt" else "vlie"
    for profile in ("debug", "release"):
        binary = REPOSITORY / "target" / profile / name
        if binary.is_file():
            return binary
    return None


def java_home():
    """The JDK `java` runs, found before a spec gets its own XDG directories."""
    if home := os.environ.get("JAVA_HOME"):
        return home
    if not shutil.which("java"):
        return None
    shown = subprocess.run(["java", "-XshowSettings:properties", "-version"],
                           text=True, capture_output=True, check=False, timeout=60)
    found = re.search(r"java\.home = (.+)", shown.stderr)
    return found.group(1).strip() if found else None


class Specs(unittest.TestCase):
    def missing(self, what):
        if REQUIRED:
            self.fail(f"{what} is required")
        self.skipTest(f"{what} is required")

    def spec(self, name, needs_server=True, **extra):
        if not NVIM:
            self.missing("Neovim")
        binary = server()
        if needs_server and not binary:
            self.missing("a built vlie")
        with tempfile.TemporaryDirectory(prefix="vlie-nvim-") as work:
            work = Path(work).resolve()
            env = dict(os.environ, VLIE_TEST_ROOT=str(ROOT), VLIE_TEST_WORK=str(work), **extra)
            for kind in ("CONFIG", "DATA", "STATE", "CACHE"):
                env[f"XDG_{kind}_HOME"] = str(work / kind.lower())
            env["VLIE_NO_DAEMON"] = "1"
            env["VLIE_TEST_PYTHON"] = sys.executable
            if home := java_home():
                env["JAVA_HOME"] = home
            if binary:
                env["VLIE_TEST_BINARY"] = str(binary)
                env["PATH"] = f"{binary.parent}{os.pathsep}{env['PATH']}"
            result = subprocess.run(
                [NVIM, "--headless", "-u", "NONE", "-i", "NONE", "-l",
                 str(ROOT / "test/spec" / f"{name}.lua")],
                cwd=work, env=env, text=True, capture_output=True, timeout=600, check=False,
            )
            # Checked inside the block, so a failure to remove `work` can't
            # hide the spec's own.
            if result.returncode != 0 or "SPEC-DONE" not in result.stdout + result.stderr:
                self.fail(f"{name}.lua exited {result.returncode}\n{result.stdout}\n{result.stderr}")

    def test_units(self):
        self.spec("unit", needs_server=False)

    def test_input(self):
        self.spec("input", needs_server=False)

    def test_client(self):
        self.spec("client")

    def test_trust(self):
        self.spec("trust")

    def test_workspace(self):
        self.spec("workspace")

    def test_completion(self):
        self.spec("completion")

    def test_treesitter(self):
        parsers = os.environ.get("VLIE_TEST_PARSERS")
        if not parsers:
            self.missing("VLIE_TEST_PARSERS (test/build-parsers.py)")
        if not os.environ.get("VLIE_TEST_PLUGINS"):
            self.missing("VLIE_TEST_PLUGINS (nvim-treesitter)")
        self.spec("treesitter", needs_server=False, VLIE_TEST_PARSERS=parsers)


class Manifests(unittest.TestCase):
    """What the published plugin copies from the repository stays equal to it."""

    def test_grammar_pins(self):
        pins = tomllib.loads((REPOSITORY / "grammars/tree-sitter/pins.toml").read_text())
        lua = (ROOT / "lua/vlie/pins.lua").read_text()
        for language, pin in pins["grammars"].items():
            block = re.search(rf"\b{language} = {{(.*?)\n  }}", lua, re.S).group(1)
            self.assertIn(f"url = '{pin['repository']}'", block)
            self.assertIn(f"revision = '{pin['commit']}'", block)

    def test_version(self):
        cargo = tomllib.loads((REPOSITORY / "Cargo.toml").read_text())
        version = cargo["workspace"]["package"]["version"]
        self.assertIn(f"return '{version}'", (ROOT / "lua/vlie/version.lua").read_text())

    def test_settings_schema(self):
        binary = server()
        if not binary:
            if REQUIRED:
                self.fail("a built vlie is required")
            self.skipTest("a built vlie is required")
        schema = subprocess.run(
            [binary, "lsp", "--settings-schema"], env=dict(os.environ, VLIE_NO_DAEMON="1"),
            text=True, capture_output=True, check=True, timeout=60,
        ).stdout
        vscode = (REPOSITORY / "editors/vscode/schema/settings.schema.json").read_text()
        self.assertEqual(json.loads(schema), json.loads(vscode))
        def table(name):
            """The kinds of a Lua table of `settings.lua`, as JSON schema says them."""
            lua = (ROOT / "lua/vlie/settings.lua").read_text()
            body = re.search(rf"M\.{name} = {{(.*?)\n}}", lua, re.S).group(1)
            found = {}
            for key, kind in re.findall(r"\['([\w.]+)'\] = ('\w+'|{[^}]*})", body):
                values = re.findall(r"'(\w+)'", kind)
                if kind.startswith("{"):
                    found[key] = ("string", values)
                else:
                    found[key] = ({"table": "object"}.get(values[0], values[0]), None)
            return found

        def kinds(properties, keys):
            return {key: (properties[f"vlie.{key}"]["type"], properties[f"vlie.{key}"].get("enum"))
                    for key in keys}

        server_properties = json.loads(schema)["properties"]
        self.assertEqual(table("schema"),
                         kinds(server_properties, [k.removeprefix("vlie.") for k in server_properties]))
        manifest = json.loads((REPOSITORY / "editors/vscode/package.json").read_text())
        contributed = manifest["contributes"]["configuration"]
        properties = {}
        for section in contributed if isinstance(contributed, list) else [contributed]:
            properties.update(section["properties"])
        client = table("client_schema")
        self.assertEqual(client, kinds(properties, client))

    def test_semantic_legend(self):
        """Every entry of the server's legend past the LSP's has a highlight link."""
        source = (REPOSITORY / "crates/vlie-service/src/semantic_tokens.rs").read_text()

        def legend(name):
            body = re.search(rf"pub const {name}: &\[&str\] = &\[(.*?)\];", source, re.S).group(1)
            return re.findall(r'"(\w+)"', body)

        types = set("namespace type class enum interface struct typeParameter parameter variable "
                    "property enumMember event function method macro keyword modifier comment "
                    "string number regexp operator decorator".split())
        modifiers = set("declaration definition readonly static deprecated abstract async "
                        "modification documentation defaultLibrary".split())
        highlights = (ROOT / "lua/vlie/highlights.lua").read_text()
        help_text = (ROOT / "doc/vlie.txt").read_text()
        for group in ([f"@lsp.type.{name}" for name in legend("TOKEN_TYPES") if name not in types]
                      + [f"@lsp.mod.{name}" for name in legend("TOKEN_MODIFIERS")
                         if name not in modifiers]):
            self.assertIn(f"['{group}']", highlights)
            self.assertIn(group, help_text)


if __name__ == "__main__":
    unittest.main()
