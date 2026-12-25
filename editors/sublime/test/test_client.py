# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check the Sublime Text package."""

import ast
import json
from pathlib import Path
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[1]


class SublimeClient(unittest.TestCase):
    def test_package(self):
        settings = json.loads((ROOT / "LSP-vlie.sublime-settings").read_text())
        self.assertEqual(settings["command"], ["vlie", "lsp"])
        self.assertTrue(settings["enabled"])
        self.assertIn("source.java", settings["selector"])
        commands = json.loads((ROOT / "LSP-vlie.sublime-commands").read_text())
        self.assertEqual(commands[0]["command"], "lsp_restart_server")
        metadata = json.loads((ROOT / "package.json").read_text())
        workspace = tomllib.loads((ROOT.parents[1] / "Cargo.toml").read_text())
        self.assertEqual(metadata["name"], "LSP-vlie")
        self.assertEqual(metadata["version"], workspace["workspace"]["package"]["version"])
        module = ast.parse((ROOT / "plugin.py").read_text())
        hooks = {fn.name for fn in module.body if isinstance(fn, ast.FunctionDef)}
        self.assertTrue({"plugin_loaded", "plugin_unloaded"} <= hooks)


if __name__ == "__main__":
    unittest.main()
