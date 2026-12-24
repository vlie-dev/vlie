# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Exercise the published installer in a temporary directory against a draft."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def main():
    version = sys.argv[1]
    windows = os.name == "nt"
    script = "install.ps1" if windows else "install.sh"
    interpreter = ["pwsh", "-NoProfile", "-File"] if windows else ["sh"]
    github = shutil.which("gh")
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        subprocess.run(
            [github, "release", "download", "v" + version, "--repo",
             "vlie-dev/vlie", "--pattern", script, "--dir", temp], check=True
        )
        destination = root / "installed pair"
        command = interpreter + [str(root / script), "--version", version, "--dir", str(destination)]
        subprocess.run(command, check=True)
        suffix = ".exe" if windows else ""
        client = destination / ("vlie" + suffix)
        engine = destination / ("vlied" + suffix)
        assert subprocess.check_output([client, "version"], text=True).strip() == "vlie " + version
        assert engine.is_file()
        before = (client.read_bytes(), engine.read_bytes())
        subprocess.run(command, check=True)
        # Interpose only the download utility; corrupt the real downloaded archive.
        proxy = root / "proxy"
        proxy.mkdir()
        wrapper = proxy / "corrupt.py"
        wrapper.write_text(
            "import pathlib, subprocess, sys\n"
            f"result = subprocess.run([{github!r}, *sys.argv[1:]])\n"
            "if result.returncode == 0 and sys.argv[1:3] == ['release', 'download']:\n"
            "    asset = sys.argv[sys.argv.index('--pattern') + 1]\n"
            "    if asset.endswith(('.zip', '.tar.gz')):\n"
            "        directory = pathlib.Path(sys.argv[sys.argv.index('--dir') + 1])\n"
            "        with (directory / asset).open('ab') as archive:\n"
            "            archive.write(b'corrupted')\n"
            "sys.exit(result.returncode)\n"
        )
        if windows:
            (proxy / "gh.cmd").write_text(f'@"{sys.executable}" "{wrapper}" %*\n')
        else:
            shim = proxy / "gh"
            shim.write_text(f'#!/bin/sh\nexec "{sys.executable}" "{wrapper}" "$@"\n')
            shim.chmod(0o755)
        env = dict(os.environ, PATH=str(proxy) + os.pathsep + os.environ["PATH"])
        result = subprocess.run(command, env=env, text=True, capture_output=True)
        assert result.returncode != 0, "Corrupted archive was accepted"
        assert "does not match SHA256SUMS" in result.stderr, result.stderr
        assert (client.read_bytes(), engine.read_bytes()) == before, "Failed install changed the pair"


if __name__ == "__main__":
    main()
