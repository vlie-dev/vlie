# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check the Neovim client."""

from pathlib import Path
import shutil
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[1]


class NeovimClient(unittest.TestCase):
    def test_configuration(self):
        plugin = (ROOT / "plugin/vlie.lua").read_text()
        lua = (ROOT / "lua/vlie/init.lua").read_text()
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
    def test_sync_actions(self):
        subprocess.run(["nvim", "--headless", "-u", "NONE", "-l", "test/sync-actions.lua"],
                       cwd=ROOT, timeout=10, check=True)


if __name__ == "__main__":
    unittest.main()
