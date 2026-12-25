# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Tests for tools/check-zed.py, the pin-parity and version-parity check."""

import importlib.util
import json
import shutil
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SPEC = importlib.util.spec_from_file_location("check_zed", ROOT / "tools" / "check-zed.py")
check_zed = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check_zed)
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]

FILES = [
    "Cargo.toml",
    "grammars/tree-sitter/pins.toml",
    "editors/zed/extension.toml",
    "editors/zed/Cargo.toml",
    "editors/zed/Cargo.lock",
]


class CheckZed(unittest.TestCase):
    def copy(self):
        """A scratch repository holding just the files the check reads."""
        scratch = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, scratch)
        for name in FILES:
            (scratch / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / name, scratch / name)
        return scratch

    def edit(self, scratch, name, old, new):
        path = scratch / name
        text = path.read_text()
        self.assertIn(old, text)
        path.write_text(text.replace(old, new, 1))

    def test_the_repository_agrees(self):
        self.assertEqual(check_zed.problems(ROOT), [])

    def test_a_moved_commit_fails(self):
        scratch = self.copy()
        self.edit(scratch, "grammars/tree-sitter/pins.toml", "d6af96d2", "00000000")
        found = check_zed.problems(scratch)
        self.assertEqual(len(found), 1)
        self.assertIn("[grammars.kotlin] commit", found[0])

    def test_a_moved_repository_fails(self):
        scratch = self.copy()
        self.edit(
            scratch,
            "editors/zed/extension.toml",
            "https://github.com/fwcd/tree-sitter-kotlin",
            "https://example.com/tree-sitter-kotlin",
        )
        found = check_zed.problems(scratch)
        self.assertEqual(len(found), 1)
        self.assertIn("[grammars.kotlin] repository", found[0])

    def test_an_unpinned_grammar_fails(self):
        scratch = self.copy()
        with (scratch / "editors/zed/extension.toml").open("a") as file:
            file.write('\n[grammars.scala]\nrepository = "x"\ncommit = "y"\n')
        self.assertIn("no pin", check_zed.problems(scratch)[0])

    def test_a_version_skew_fails(self):
        scratch = self.copy()
        self.edit(scratch, "editors/zed/extension.toml", f'version = "{VERSION}"', 'version = "9.9.8"')
        self.edit(scratch, "editors/zed/Cargo.toml", f'version = "{VERSION}"', 'version = "9.9.9"')
        found = check_zed.problems(scratch)
        self.assertEqual(len(found), 2)

    def test_a_stale_lockfile_fails(self):
        scratch = self.copy()
        self.edit(
            scratch,
            "editors/zed/Cargo.lock",
            f'name = "vlie-zed"\nversion = "{VERSION}"',
            'name = "vlie-zed"\nversion = "0.0.0"',
        )
        found = check_zed.problems(scratch)
        self.assertEqual(len(found), 1)
        self.assertIn("Cargo.lock", found[0])

    def test_each_language_offers_the_sync_task(self):
        for language in ("java", "kotlin"):
            path = ROOT / "editors" / "zed" / "languages" / language / "tasks.json"
            tasks = json.loads(path.read_text())
            self.assertEqual(len(tasks), 1)
            self.assertEqual(tasks[0]["label"], "Vlie: sync project")
            self.assertEqual(tasks[0]["command"], "vlie")
            self.assertEqual(tasks[0]["args"], ["sync"])
            self.assertEqual(tasks[0]["cwd"], "$ZED_WORKTREE_ROOT")


if __name__ == "__main__":
    unittest.main()
