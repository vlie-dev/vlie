# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check the Emacs client.

The input test drives Eglot, and lsp-mode when `VLIE_TEST_PLUGINS` holds it
and its dependencies, one directory each. `VLIE_TEST_EMACS` names the Emacs.
A missing tool skips it, unless `VLIE_TEST_REQUIRE` is set, as in CI.
"""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
EMACS = os.environ.get("VLIE_TEST_EMACS") or shutil.which("emacs")
PLUGINS = os.environ.get("VLIE_TEST_PLUGINS")
REQUIRED = os.environ.get("VLIE_TEST_REQUIRE")


class EmacsClient(unittest.TestCase):
    def test_configuration(self):
        elisp = (ROOT / "vlie.el").read_text()
        for item in ("java-mode", "kotlin-mode", "lsp-register-client",
                     "eglot-server-programs", '"vlie" "lsp"', '"vlie" "sync"',
                     "eglot-reconnect", "lsp-workspace-restart", "(defun vlie-restart",
                     "(vlie-restart)", "vlie-eglot-server", '"vlie/inputRequest"',
                     "(eql vlie/inputRequest)", "vlieInputRequest"):
            self.assertIn(item, elisp)
        self.assertEqual(elisp.count("("), elisp.count(")"))

    def missing(self, what):
        if REQUIRED:
            self.fail(f"{what} is required")
        self.skipTest(f"{what} is required")

    def input_request(self, test):
        if not EMACS:
            self.missing("Emacs")
        with tempfile.TemporaryDirectory() as temporary:
            work = Path(temporary)
            server = ROOT.parent / "testing" / "input_server.py"
            launcher = work / "vlie"
            launcher.write_text(f'#!/bin/sh\nexec "{sys.executable}" "{server}" '
                                '"$VLIE_TEST_REPORT"\n')
            launcher.chmod(0o755)
            env = dict(os.environ, HOME=temporary, VLIE_TEST_REPORT=str(work / "input.json"),
                       PATH=f"{temporary}{os.pathsep}{os.environ['PATH']}")
            command = [EMACS, "--batch", "-Q", "-L", str(ROOT)]
            for plugin in sorted(Path(PLUGINS).iterdir()) if PLUGINS else []:
                command += ["-L", str(plugin)]
            command += ["-l", str(ROOT / "test" / "vlie-input-test.el"),
                        "--eval", f'(ert-run-tests-batch-and-exit "{test}")']
            result = subprocess.run(command, cwd=work, env=env, text=True,
                                    capture_output=True, timeout=120, check=False)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("Ran 1 tests, 1 results as expected", result.stderr)

    def test_eglot_input_request(self):
        self.input_request("vlie-eglot-input-request")

    def test_lsp_mode_input_request(self):
        if not PLUGINS:
            self.missing("VLIE_TEST_PLUGINS (lsp-mode)")
        self.input_request("vlie-lsp-mode-input-request")


if __name__ == "__main__":
    unittest.main()
