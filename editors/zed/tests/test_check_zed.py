# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Tests for tools/check-zed.py, the pin-parity and version-parity check."""

import importlib.util
import shutil
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SPEC = importlib.util.spec_from_file_location("check_zed", ROOT / "tools" / "check-zed.py")
check_zed = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check_zed)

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
        self.edit(scratch, "editors/zed/extension.toml", 'version = "0.0.1"', 'version = "0.0.2"')
        self.edit(scratch, "editors/zed/Cargo.toml", 'version = "0.0.1"', 'version = "0.0.3"')
        found = check_zed.problems(scratch)
        self.assertEqual(len(found), 2)

    def test_a_stale_lockfile_fails(self):
        scratch = self.copy()
        self.edit(
            scratch,
            "editors/zed/Cargo.lock",
            'name = "vlie-zed"\nversion = "0.0.1"',
            'name = "vlie-zed"\nversion = "0.0.0"',
        )
        found = check_zed.problems(scratch)
        self.assertEqual(len(found), 1)
        self.assertIn("Cargo.lock", found[0])


if __name__ == "__main__":
    unittest.main()
