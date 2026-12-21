# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Regression checks for the release and contribution scripts."""

import runpy
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
RELEASE = runpy.run_path(TOOLS / "release-notes.py")
CONTRIBUTION = runpy.run_path(TOOLS / "check-contribution.py")
HEADERS = runpy.run_path(TOOLS / "license-headers.py")


class Versions(unittest.TestCase):
    def test_patch_number_is_monotonic_and_ignores_other_channels(self):
        next_version = RELEASE["next_pre_alpha"]
        self.assertEqual(next_version(["v0.1.0", "v0.0.4", "v0.0.10"]), "0.0.11")
        self.assertEqual(next_version(["v0.1.0"]), "0.0.1")

    def test_uses_only_the_tagged_version_notes(self):
        changelog = "## [Unreleased]\n\nNext\n\n## [0.0.1] - 2026-12-21\n\nFirst.\n\n## Older\n"
        self.assertEqual(RELEASE["notes"](changelog, "0.0.1"), "First.")
        with self.assertRaisesRegex(ValueError, "no release section"):
            RELEASE["notes"](changelog, "0.0.2")


class SquashMessages(unittest.TestCase):
    def test_closing_and_partial_changes(self):
        check = CONTRIBUTION["check_message"]
        title = "fix(resolve): accept qualified interface defaults"
        self.assertEqual(check(title, "Review direct interfaces.\n\nCloses #1\nRefs: #1", 2), [])
        self.assertEqual(check(title, "Review direct interfaces.\n\nRefs: #1", 2), [])
        self.assertTrue(check(title, "Review direct interfaces.\n\nCloses #2\nRefs: #1", 2))

    def test_rejects_long_title_or_body(self):
        check = CONTRIBUTION["check_message"]
        self.assertTrue(check("fix(resolve): " + "x" * 60, "A reason.\n\nRefs: #1", 1234))
        self.assertTrue(check("fix(resolve): fix imports", "x" * 321 + "\n\nRefs: #1", 2))

    def test_requires_the_author_signoff_on_each_commit(self):
        with tempfile.TemporaryDirectory() as repo:
            def git(*args):
                return subprocess.check_output(
                    ["git", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                     "-c", "commit.gpgsign=false", "-C", repo, *args],
                    text=True,
                    stderr=subprocess.DEVNULL,
                ).strip()

            git("init")
            git("commit", "--allow-empty", "-m", "base")
            base = git("rev-parse", "HEAD")
            git("commit", "--allow-empty", "--signoff", "-m", "signed")
            signed = git("rev-parse", "HEAD")
            self.assertEqual(CONTRIBUTION["check_signoffs"](base, signed, cwd=repo), [])
            git("commit", "--allow-empty", "-m", "unsigned")
            head = git("rev-parse", "HEAD")
            self.assertEqual(
                CONTRIBUTION["check_signoffs"](base, head, cwd=repo),
                [f"{head[:12]}: missing Signed-off-by trailer for the commit author."],
            )


class DependabotPolicy(unittest.TestCase):
    def setUp(self):
        self.repo = "vlie-dev/vlie"
        repository = {"full_name": self.repo}
        self.pr = {
            "user": {"login": "dependabot[bot]", "type": "Bot"},
            "state": "open",
            "head": {"repo": repository, "sha": "a" * 40},
            "base": {"repo": repository, "ref": "main"},
            "commits": 1,
            "changed_files": 1,
        }
        self.commit = {
            "sha": self.pr["head"]["sha"],
            "author": {"login": "dependabot[bot]"},
            "committer": {"login": "web-flow"},
            "commit": {"verification": {"verified": True}},
        }
        self.file = {"filename": "editors/vscode/package-lock.json", "status": "modified"}

    def validate(self):
        return CONTRIBUTION["bot_scope"](self.pr, self.repo, [self.commit], [self.file])

    def test_prepares_conventional_text_from_a_verified_dependency_update(self):
        paths = self.validate()
        message = CONTRIBUTION["bot_message"](241, paths)
        self.assertEqual(message["title"], "build(deps): update VS Code dependencies")
        self.assertEqual(CONTRIBUTION["check_message"](message["title"], message["body"], 241), [])
        self.assertTrue(message["body"].endswith("Refs: #241"))

    def test_rejects_an_unverified_commit_or_a_changed_head(self):
        self.commit["commit"]["verification"]["verified"] = False
        with self.assertRaisesRegex(ValueError, "must be verified"):
            self.validate()
        self.commit["commit"]["verification"]["verified"] = True
        self.pr["head"]["sha"] = "b" * 40
        with self.assertRaisesRegex(ValueError, "does not match the reviewed head"):
            self.validate()

    def test_rejects_a_source_change_or_fork(self):
        self.file["filename"] = ".github/workflows/ci.yml"
        with self.assertRaisesRegex(ValueError, "outside the supported dependency"):
            self.validate()
        self.file["filename"] = "editors/vscode/package-lock.json"
        self.pr["head"]["repo"] = {"full_name": "someone/vlie"}
        with self.assertRaisesRegex(ValueError, "from this repository"):
            self.validate()


class LicenseHeaders(unittest.TestCase):
    COPYRIGHT = b"2026 Example Team"

    def test_preserves_script_header_and_line_endings(self):
        path = Path("tools/example.py")
        source = b"#!/usr/bin/env python3\r\n# coding: utf-8\r\nprint(1)\r\n"
        update = HEADERS["header_change"]
        result = update(path, source, b"#", self.COPYRIGHT)
        self.assertEqual(
            result,
            b"#!/usr/bin/env python3\r\n# coding: utf-8\r\n"
            b"# SPDX-FileCopyrightText: 2026 Example Team\r\n"
            b"# SPDX-License-Identifier: Apache-2.0\r\n\r\nprint(1)\r\n",
        )
        self.assertEqual(update(path, result, b"#"), result)

    def test_preserves_rust_inner_attributes_and_emacs_file_header(self):
        update = HEADERS["header_change"]
        self.assertEqual(
            update(Path("src/lib.rs"), b"#![no_std]\n", b"//", self.COPYRIGHT),
            b"// SPDX-FileCopyrightText: 2026 Example Team\n"
            b"// SPDX-License-Identifier: Apache-2.0\n\n#![no_std]\n",
        )
        self.assertEqual(
            update(Path("vlie.el"), b";;; vlie.el --- Vlie -*- lexical-binding: t -*-\n", b";;", self.COPYRIGHT),
            b";;; vlie.el --- Vlie -*- lexical-binding: t -*-\n"
            b";; SPDX-FileCopyrightText: 2026 Example Team\n;; SPDX-License-Identifier: Apache-2.0\n",
        )

    def test_excludes_fixtures_and_rejects_conflicting_identifiers(self):
        comment_for = HEADERS["comment_for"]
        excluded_paths = (
            "tests/recovery/A.java", "tools/test-fixtures/Box.java",
            "grammars/corpus/Modern.kt", "crates/plugin/vendor/lib.rs",
        )
        for path in excluded_paths:
            self.assertIsNone(comment_for(Path(path)))
        with self.assertRaisesRegex(ValueError, "existing license 'MIT'"):
            HEADERS["header_change"](Path("src/lib.rs"), b"// SPDX-License-Identifier: MIT\n", b"//")

    def test_distinguishes_license_headers_from_comment_examples(self):
        update = HEADERS["header_change"]
        path = Path("src/fault.c")
        example = b"// Example: SPDX-License-Identifier: Apache-2.0\nint x;\n"
        self.assertEqual(
            update(path, example, b"//", self.COPYRIGHT),
            b"// SPDX-FileCopyrightText: 2026 Example Team\n"
            b"// SPDX-License-Identifier: Apache-2.0\n\n" + example,
        )
        apache = (
            b"/*\n * SPDX-FileCopyrightText: 2019 Original author\n"
            b" * SPDX-License-Identifier: Apache-2.0\n */\nint x;\n"
        )
        self.assertEqual(update(path, apache, b"//"), apache)
        self.assertEqual(update(path, apache, b"//", self.COPYRIGHT), apache)
        with self.assertRaisesRegex(ValueError, "existing license 'MIT'"):
            update(path, b"/* SPDX-License-Identifier: MIT */\nint x;\n", b"//")
        with self.assertRaisesRegex(ValueError, "attribution or license notice needs review"):
            update(path, b"/* Copyright 2019 Example */\nint x;\n", b"//")
        with self.assertRaisesRegex(ValueError, "existing license 'MIT'"):
            update(Path("plugin.lua"), b"--[=[\nSPDX-License-Identifier: MIT\n]=]\n", b"--")

    def test_completes_an_existing_spdx_header_without_replacing_notices(self):
        update = HEADERS["header_change"]
        path = Path("src/lib.rs")
        license_line = b"// SPDX-License-Identifier: Apache-2.0\n"
        original_notice = b"// SPDX-FileCopyrightText: 2019 Original author\n"
        with self.assertRaisesRegex(ValueError, "missing SPDX-FileCopyrightText"):
            update(path, license_line, b"//")
        self.assertEqual(
            update(path, license_line, b"//", self.COPYRIGHT),
            b"// SPDX-FileCopyrightText: 2026 Example Team\n" + license_line,
        )
        self.assertEqual(
            update(path, original_notice, b"//", self.COPYRIGHT), license_line + original_notice,
        )

    def test_checks_the_staged_blob_without_mutating_the_index(self):
        with tempfile.TemporaryDirectory() as repo:
            subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
            subprocess.run(["git", "config", "core.fsmonitor", "false"], cwd=repo, check=True)
            source = Path(repo, "lib.rs")
            source.write_bytes(b"fn example() {}\n")
            subprocess.run(["git", "add", "lib.rs"], cwd=repo, check=True)
            script = [sys.executable, TOOLS / "license-headers.py"]
            subprocess.run([*script, "--apply"], cwd=repo, check=True, capture_output=True)
            self.assertIn(b" Vlie Development Team\n", source.read_bytes())
            staged = subprocess.run([*script, "--staged"], cwd=repo, check=False, capture_output=True)
            self.assertEqual(staged.returncode, 1)
            self.assertIn(b"lib.rs: missing SPDX-FileCopyrightText", staged.stdout)
            subprocess.run(["git", "add", "lib.rs"], cwd=repo, check=True)
            subprocess.run([*script, "--staged"], cwd=repo, check=True, capture_output=True)

    def test_checks_a_staged_change_from_symlink_to_regular_source(self):
        with tempfile.TemporaryDirectory() as repo:
            subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
            subprocess.run(["git", "config", "core.fsmonitor", "false"], cwd=repo, check=True)
            target = subprocess.check_output(
                ["git", "hash-object", "-w", "--stdin"], cwd=repo, input=b"target.rs"
            ).decode().strip()
            subprocess.run(
                ["git", "update-index", "--add", "--cacheinfo", f"120000,{target},lib.rs"],
                cwd=repo, check=True,
            )
            script = [sys.executable, TOOLS / "license-headers.py", "--staged"]
            result = subprocess.run(script, cwd=repo, check=True, capture_output=True)
            self.assertIn(b"0 checked", result.stdout)
            subprocess.run(
                ["git", "-c", "core.hooksPath=.no-hooks", "-c", "commit.gpgsign=false",
                 "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                 "commit", "-qm", "symlink fixture"],
                cwd=repo, check=True,
            )
            Path(repo, "lib.rs").write_bytes(b"fn example() {}\n")
            subprocess.run(["git", "add", "lib.rs"], cwd=repo, check=True)
            result = subprocess.run(script, cwd=repo, check=False, capture_output=True)
            self.assertEqual(result.returncode, 1)
            self.assertIn(b"lib.rs: missing SPDX-FileCopyrightText", result.stdout)


if __name__ == "__main__":
    unittest.main()
