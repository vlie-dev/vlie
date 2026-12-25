# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check the preparation of the end-to-end projects."""

import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parent


class Prepare(unittest.TestCase):
    def test_cache_falls_back_to_the_central_mirror(self):
        spec = importlib.util.spec_from_file_location("prepare", ROOT / "prepare.py")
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
