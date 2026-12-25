# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check the Helix client."""

from pathlib import Path
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[1]


class HelixClient(unittest.TestCase):
    def test_configuration(self):
        config = tomllib.loads((ROOT / "languages.toml").read_text())
        self.assertEqual(config["language-server"]["vlie"],
                         {"command": "vlie", "args": ["lsp"]})
        languages = {lang["name"]: lang for lang in config["language"]}
        self.assertEqual(set(languages), {"java", "kotlin"})
        for language in languages.values():
            self.assertEqual(language["language-servers"], ["vlie"])
        self.assertIn("formatter", languages["java"])


if __name__ == "__main__":
    unittest.main()
