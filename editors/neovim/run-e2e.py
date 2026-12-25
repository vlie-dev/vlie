# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Run the installed Neovim client against fresh copies of the shared fixtures."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent
FIXTURES = Path(os.environ.get("VLIE_E2E_FIXTURES", ROOT.parent / "vscode/test/e2e"))


def main():
    for name in ("maven", "gradle"):
        with tempfile.TemporaryDirectory(prefix=f"vlie-nvim-{name}-") as directory:
            workspace = Path(directory) / "workspace"
            shutil.copytree(FIXTURES / name, workspace)
            env = dict(
                os.environ,
                VLIE_NVIM_CLIENT=str(ROOT),
                XDG_DATA_HOME=str(Path(directory) / "data"),
                XDG_STATE_HOME=str(Path(directory) / "state"),
                VLIE_E2E_PROJECT=str(workspace),
                PATH=str(Path(os.environ["VLIE_E2E_BINARY"]).parent if "VLIE_E2E_BINARY" in os.environ
                         else ROOT.parent.parent / "target/release") + os.pathsep + os.environ["PATH"],
            )
            subprocess.run(
                ["nvim", "--headless", "-u", "NONE", "-i", "NONE", "-l", str(ROOT / "e2e.lua")],
                cwd=workspace, env=env, check=True, timeout=360,
            )


if __name__ == "__main__":
    main()
