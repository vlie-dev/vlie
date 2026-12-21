# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check or add SPDX headers to Vlie source files selected by Git."""

import argparse
import os
import re
import subprocess
from pathlib import Path
from time import gmtime

COMMENTS = {
    **dict.fromkeys(
        (".c", ".gradle", ".java", ".kt", ".kts", ".mjs", ".rs", ".ts", ".ungram"), b"//"
    ),
    **dict.fromkeys((".py", ".sh", ".star"), b"#"),
    ".el": b";;",
    ".lua": b"--",
}
SPDX = b"SPDX-License-Identifier:"
COPYRIGHT = b"SPDX-FileCopyrightText:"
LICENSE = b"Apache-2.0"
COPYRIGHT_HOLDER = "Vlie Development Team"
UTF8_BOM = b"\xef\xbb\xbf"
PYTHON_ENCODING = re.compile(rb"\s*#.*?coding[:=]\s*[-\w.]+")
LUA_BLOCK = re.compile(rb"--\[(=*)\[")
ATTRIBUTION = re.compile(
    rb"(?:copyright\b|\xc2\xa9|licensed under\b|permission is hereby granted\b)",
    re.IGNORECASE,
)


def comment_for(path):
    if path.parts[0] == "tests" or path.parts[:2] == ("grammars", "corpus"):
        return None
    if any(part in {"fixtures", "test-fixtures", "third-party", "vendor"} for part in path.parts):
        return None
    if path.parent == Path(".githooks"):
        return b"#"
    return COMMENTS.get(path.suffix)


def leading_comments(lines, comment):
    end = None
    for line in lines:
        text = line.strip()
        if end is None:
            if not text:
                continue
            if comment == b"//" and text.startswith(b"/*"):
                text, end = text[2:], b"*/"
            elif comment == b"--" and (block := LUA_BLOCK.match(text)):
                text, end = text[block.end():], b"]" + block[1] + b"]"
            elif comment == b";;" and text.startswith(b";"):
                yield text.lstrip(b"; \t")
                continue
            elif text.startswith(comment):
                content = text[len(comment):]
                if comment == b"//" and content[:1] in (b"!", b"/"):
                    content = content[1:]
                yield content.lstrip()
                continue
            else:
                break

        content, delimiter, trailing = text.partition(end)
        yield content.lstrip(b" *\t").rstrip()
        if delimiter:
            end = None
            if trailing.strip():
                break


def header_change(path, contents, comment, copyright_text=None):
    """Return the header edit, or reject a conflicting license without writing."""
    newline = b"\r\n" if contents.partition(b"\n")[0].endswith(b"\r") else b"\n"
    lines = contents.removeprefix(UTF8_BOM).splitlines(keepends=True)
    start = 0
    if lines and lines[0].startswith(b"#!") and not lines[0].startswith(b"#!["):
        start = 1
    if path.suffix == ".el" and lines and lines[0].startswith(b";;; "):
        start = 1
    if path.suffix == ".py":
        if lines and PYTHON_ENCODING.match(lines[0]):
            start = 1
        elif (
            len(lines) > 1
            and (not lines[0].strip() or lines[0].lstrip().startswith(b"#"))
            and PYTHON_ENCODING.match(lines[1])
        ):
            start = 2

    found_license = False
    found_copyright = False
    existing_notice = False
    for text in leading_comments(lines[start:], comment):
        if text.startswith(SPDX):
            license_id = text.removeprefix(SPDX).strip()
            if license_id != LICENSE:
                raise ValueError(f"existing license {license_id.decode(errors='replace')!r} needs review")
            found_license = True
        elif text.startswith(COPYRIGHT):
            if not text.removeprefix(COPYRIGHT).strip():
                raise ValueError("empty SPDX-FileCopyrightText needs review")
            found_copyright = True
        else:
            existing_notice |= bool(ATTRIBUTION.match(text))
    if found_license and found_copyright:
        return contents
    if existing_notice:
        raise ValueError("existing attribution or license notice needs review")

    additions = []
    if not found_copyright:
        if copyright_text is None:
            raise ValueError("missing SPDX-FileCopyrightText; run `mise run add-license-headers`")
        additions.append(COPYRIGHT + b" " + copyright_text)
    if not found_license:
        additions.append(SPDX + b" " + LICENSE)

    prefix = b"".join(lines[:start])
    if prefix and not prefix.endswith(b"\n"):
        prefix += newline
    trailer = b"".join(lines[start:])
    bom = UTF8_BOM if contents.startswith(UTF8_BOM) else b""
    header = b"".join(comment + b" " + tag + newline for tag in additions)
    separator = newline if trailer and not (found_license or found_copyright) else b""
    return bom + prefix + header + separator + trailer


def git(*args):
    return subprocess.check_output(["git", *args])


def staged_paths():
    # Disable rename detection so each raw record has one path. A rename then
    # appears as an addition and a deletion, and only the addition is checked.
    records = git("diff", "--cached", "--raw", "--no-renames", "--diff-filter=AMT", "-z")
    fields = records.removesuffix(b"\0").split(b"\0") if records else []
    return {
        path for metadata, path in zip(fields[::2], fields[1::2])
        if metadata.split()[1] in (b"100644", b"100755")
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--apply", action="store_true", help="add missing headers in the worktree")
    mode.add_argument("--staged", action="store_true", help="check staged versions of changed files")
    parser.add_argument("--copyright", help="copyright notice for --apply, including the year")
    args = parser.parse_args()
    if args.copyright is not None and (
        not args.apply or not args.copyright.strip() or len(args.copyright.splitlines()) != 1
        or any(char in args.copyright for char in "\r\n")
    ):
        parser.error("--copyright requires --apply and a non-empty single-line notice")
    copyright_text = None
    if args.apply:
        notice = args.copyright or f"{gmtime().tm_year} {COPYRIGHT_HOLDER}"
        copyright_text = notice.strip().encode("utf-8")
    os.chdir(os.fsdecode(git("rev-parse", "--show-toplevel").removesuffix(b"\n")))
    paths = (
        staged_paths()
        if args.staged
        else set(git("ls-files", "--cached", "--others", "--exclude-standard", "-z").split(b"\0"))
    )
    checked = changed = failures = missing = 0
    for name in sorted(paths - {b""}):
        path = Path(os.fsdecode(name))
        comment = comment_for(path)
        if comment is None:
            continue
        if not args.staged and (path.is_symlink() or not path.is_file()):
            continue
        checked += 1
        try:
            contents = git("show", f":{path}") if args.staged else path.read_bytes()
            updated = header_change(path, contents, comment, copyright_text)
            if updated != contents:
                if args.apply:
                    path.write_bytes(updated)
                    changed += 1
                else:
                    missing += 1
                    raise ValueError("missing SPDX-License-Identifier: Apache-2.0")
        except (OSError, ValueError, subprocess.CalledProcessError) as error:
            print(f"{path}: {error}")
            failures += 1
    print(f"SPDX headers: {checked} checked, {changed} added, {failures} errors.")
    if missing:
        print("Run `mise run add-license-headers` and stage the updated files before committing.")
    return int(bool(failures))


if __name__ == "__main__":
    raise SystemExit(main())
