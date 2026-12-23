#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Version metadata shared by release and packaging tools."""

import argparse
import re
from dataclasses import dataclass


PATTERN = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-(pre-alpha|alpha|beta|rc))?")


@dataclass(frozen=True)
class ReleaseVersion:
    numbers: tuple[int, int, int]
    suffix: str

    @property
    def numeric(self):
        return ".".join(map(str, self.numbers))

    @property
    def full(self):
        return f"{self.numeric}-{self.suffix}" if self.suffix else self.numeric

    @property
    def prerelease(self):
        return bool(self.suffix)

    @property
    def stage(self):
        return self.suffix or "stable"

    @property
    def npm_tag(self):
        return "next" if self.prerelease else "latest"

    @property
    def order(self):
        # The permitted suffixes are single nonnumeric SemVer identifiers.
        return self.numbers, not self.prerelease, self.suffix


def parse_version(text):
    match = PATTERN.fullmatch(text)
    if not match:
        raise ValueError(f"Invalid release version: {text}")
    major, minor, patch, suffix = match.groups()
    return ReleaseVersion((int(major), int(minor), int(patch)), suffix or "")


def tagged_versions(tags):
    for tag in tags:
        if tag.startswith("v"):
            try:
                yield parse_version(tag[1:])
            except ValueError:
                continue


def check_numeric_reuse(version, releases, *, allow_same=False):
    for released in releases:
        if released.numbers == version.numbers and (not allow_same or released != version):
            raise ValueError(f"Release version {version.full} reuses numeric version {released.full}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version")
    parser.add_argument("field", choices=("numeric", "prerelease", "stage", "npm_tag", "check-tags"))
    args = parser.parse_args()
    try:
        version = parse_version(args.version)
        if args.field == "check-tags":
            import sys

            check_numeric_reuse(version, tagged_versions(line.strip() for line in sys.stdin), allow_same=True)
        else:
            value = getattr(version, args.field)
            print(str(value).lower() if isinstance(value, bool) else value)
    except ValueError as error:
        parser.exit(1, f"release: {error}\n")


if __name__ == "__main__":
    main()
