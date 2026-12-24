# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Populate the pinned Maven cache before running either editor offline."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent


def run_maven(project, *args):
    executable = shutil.which("mvn")
    if executable is None:
        raise RuntimeError("Maven must be installed via mise")
    subprocess.run([executable, "-B", *args], cwd=project, check=True)


def main():
    with tempfile.TemporaryDirectory(prefix="vlie-e2e-cache-") as directory:
        project = Path(directory) / "maven"
        shutil.copytree(ROOT / "maven", project)
        source = project / "src/main/java/example/App.java"
        source.write_text(source.read_text().replace('int broken = "wrong";', "int broken = 1;"))
        if os.environ.get("VLIE_E2E_CACHE_HIT") != "true":
            run_maven(project, "help:effective-pom", "dependency:tree", "dependency:list", "install")
        # Prove the warmed cache can do the same operations without a network.
        run_maven(project, "-o", "help:effective-pom", "dependency:tree", "dependency:list", "install")
    # MAVEN_ARGS applies to the server's own Maven subprocesses as well.
    if "GITHUB_ENV" in os.environ:
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as env:
            env.write("MAVEN_ARGS=-o\n")


if __name__ == "__main__":
    main()
