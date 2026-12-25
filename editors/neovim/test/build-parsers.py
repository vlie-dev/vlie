# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Build the pinned grammars into `<out>/parser/vlie_<language>.so` for the specs."""

from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib

PINS = Path(__file__).resolve().parents[3] / "grammars/tree-sitter/pins.toml"


def main():
    out = Path(sys.argv[1]).resolve() / "parser"
    out.mkdir(parents=True, exist_ok=True)
    for language, pin in tomllib.loads(PINS.read_text())["grammars"].items():
        with tempfile.TemporaryDirectory(prefix=f"vlie-grammar-{language}-") as source:
            def git(*arguments):
                subprocess.run(["git", "-C", source, *arguments], check=True)

            git("init", "-q")
            git("fetch", "-q", "--depth", "1", pin["repository"], pin["commit"])
            git("checkout", "-q", "FETCH_HEAD")
            src = Path(source) / "src"
            units = [str(unit) for unit in (src / "parser.c", src / "scanner.c") if unit.exists()]
            subprocess.run(["cc", "-shared", "-fPIC", "-O2", f"-I{src}", *units, "-o",
                            str(out / f"vlie_{language}.so")], check=True)


if __name__ == "__main__":
    main()
