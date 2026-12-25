# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check the Emacs client."""

from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]


class EmacsClient(unittest.TestCase):
    def test_configuration(self):
        elisp = (ROOT / "vlie.el").read_text()
        for item in ("java-mode", "kotlin-mode", "lsp-register-client",
                     "eglot-server-programs", '"vlie" "lsp"', '"vlie" "sync"',
                     "eglot-reconnect", "lsp-workspace-restart", "(defun vlie-restart",
                     "(vlie-restart)"):
            self.assertIn(item, elisp)
        self.assertEqual(elisp.count("("), elisp.count(")"))


if __name__ == "__main__":
    unittest.main()
