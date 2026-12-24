# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check the launch contract without requiring interactive editors."""

import ast
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parent


class Clients(unittest.TestCase):
    def test_neovim(self):
        plugin = (ROOT / "neovim/plugin/vlie.lua").read_text()
        lua = (ROOT / "neovim/lua/vlie/init.lua").read_text()
        self.assertIn("require('vlie').register()", plugin)
        for item in ("inlay_hint.enable", "VlieRestart", "VlieSync",
                     "VlieLog", "VlieInfo"):
            self.assertIn(item, plugin)
        for item in ("configs.vlie", "'vlie', 'lsp'", "'java', 'kotlin'",
                     ".vlie.toml", "build.gradle", "pom.xml", ".git",
                     "vim.lsp.commands['vlie.showReferences']", "locations_to_items",
                     "['window/showMessageRequest'] = show_message_request"):
            self.assertIn(item, lua)

    @unittest.skipUnless(shutil.which("nvim"), "Neovim is required for the headless action test")
    def test_neovim_sync_actions(self):
        subprocess.run(["nvim", "--headless", "-u", "NONE", "-l", "neovim/test/sync-actions.lua"],
                       cwd=ROOT, timeout=10, check=True)

    def test_emacs(self):
        elisp = (ROOT / "emacs/vlie.el").read_text()
        for item in ("java-mode", "kotlin-mode", "lsp-register-client",
                     "eglot-server-programs", '"vlie" "lsp"', '"vlie" "sync"',
                     "eglot-reconnect", "lsp-workspace-restart", "(defun vlie-restart",
                     "(vlie-restart)"):
            self.assertIn(item, elisp)
        self.assertEqual(elisp.count("("), elisp.count(")"))

    def test_helix(self):
        config = tomllib.loads((ROOT / "helix/languages.toml").read_text())
        self.assertEqual(config["language-server"]["vlie"],
                         {"command": "vlie", "args": ["lsp"]})
        languages = {lang["name"]: lang for lang in config["language"]}
        self.assertEqual(set(languages), {"java", "kotlin"})
        for language in languages.values():
            self.assertEqual(language["language-servers"], ["vlie"])
        self.assertIn("formatter", languages["java"])

    def test_sublime(self):
        package = ROOT / "sublime"
        settings = json.loads((package / "LSP-vlie.sublime-settings").read_text())
        self.assertEqual(settings["command"], ["vlie", "lsp"])
        self.assertTrue(settings["enabled"])
        self.assertIn("source.java", settings["selector"])
        commands = json.loads((package / "LSP-vlie.sublime-commands").read_text())
        self.assertEqual(commands[0]["command"], "lsp_restart_server")
        metadata = json.loads((package / "package.json").read_text())
        workspace = tomllib.loads((ROOT.parent / "Cargo.toml").read_text())
        self.assertEqual(metadata["name"], "LSP-vlie")
        self.assertEqual(metadata["version"], workspace["workspace"]["package"]["version"])
        module = ast.parse((package / "plugin.py").read_text())
        hooks = {fn.name for fn in module.body if isinstance(fn, ast.FunctionDef)}
        self.assertTrue({"plugin_loaded", "plugin_unloaded"} <= hooks)

    def test_e2e_cache_falls_back_to_the_central_mirror(self):
        spec = importlib.util.spec_from_file_location("prepare", ROOT / "vscode/test/e2e/prepare.py")
        prepare = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(prepare)
        limited = subprocess.CalledProcessError(1, "mvn")
        with tempfile.TemporaryDirectory() as directory:
            project = Path(directory) / "maven"
            with mock.patch.object(prepare, "run_maven", side_effect=[limited, None]) as maven:
                prepare.warm_cache(project)
            central, mirrored = (call.args for call in maven.call_args_list)
            self.assertEqual(central, (project, *prepare.GOALS))
            settings = Path(directory) / "mirror-settings.xml"
            self.assertEqual(mirrored, (project, "-s", str(settings), "-U", *prepare.GOALS))
            self.assertIn("<mirrorOf>central</mirrorOf>", settings.read_text(encoding="utf-8"))
            # A failure on the mirror too still fails the job.
            with mock.patch.object(prepare, "run_maven", side_effect=[limited, limited]):
                with self.assertRaises(subprocess.CalledProcessError):
                    prepare.warm_cache(project)


if __name__ == "__main__":
    unittest.main()
