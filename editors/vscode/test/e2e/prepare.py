# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Populate the pinned Maven cache before running either editor offline."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent

MODEL_GOALS = ("help:effective-pom", "process-test-sources", "-Dmaven.main.skip=true",
               "dependency:tree", "dependency:list")
GOALS = ("help:effective-pom", "dependency:tree", "dependency:list", "install")

# Maven Central rate-limits shared runner addresses. The mirror keeps Central's
# repository id, so later offline runs accept the artifacts it served.
MIRROR_SETTINGS = """<settings>
  <mirrors>
    <mirror>
      <id>central</id>
      <mirrorOf>central</mirrorOf>
      <url>https://maven-central.storage-download.googleapis.com/maven2</url>
    </mirror>
  </mirrors>
</settings>
"""


def run_maven(project, *args):
    executable = shutil.which("mvn")
    if executable is None:
        raise RuntimeError("Maven must be installed via mise")
    subprocess.run([executable, "-B", *args], cwd=project, check=True)


def warm_cache(project, goals=GOALS):
    try:
        run_maven(project, *goals)
    except subprocess.CalledProcessError:
        settings = project.parent / "mirror-settings.xml"
        settings.write_text(MIRROR_SETTINGS, encoding="utf-8")
        # -U retries the downloads whose failure Maven has cached.
        run_maven(project, "-s", str(settings), "-U", *goals)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model-project", type=Path,
                        help="Warm only the sync goals for this mixed-language fixture")
    args = parser.parse_args()
    if args.model_project is not None:
        with tempfile.TemporaryDirectory(prefix="vlie-e2e-cache-") as directory:
            project = Path(directory) / "maven"
            shutil.copytree(args.model_project, project)
            warm_cache(project, MODEL_GOALS)
            run_maven(project, "-o", *MODEL_GOALS)
        return
    with tempfile.TemporaryDirectory(prefix="vlie-e2e-cache-") as directory:
        project = Path(directory) / "maven"
        shutil.copytree(ROOT / "maven", project)
        source = project / "src/main/java/example/App.java"
        source.write_text(source.read_text().replace('int broken = "wrong";', "int broken = 1;"))
        if os.environ.get("VLIE_E2E_CACHE_HIT") != "true":
            warm_cache(project)
        # Prove the warmed cache can do the same operations without a network.
        run_maven(project, "-o", *GOALS)
    # MAVEN_ARGS applies to the server's own Maven subprocesses as well.
    if "GITHUB_ENV" in os.environ:
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as env:
            env.write("MAVEN_ARGS=-o\n")


if __name__ == "__main__":
    main()
