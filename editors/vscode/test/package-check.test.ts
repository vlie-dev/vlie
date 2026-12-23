// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { packageProblems, pngSize } from "../scripts/check-package.ts";

const clean = [
  "extension/package.json",
  "extension/dist/extension.js",
  "extension/server/vlie",
  "extension/images/icon.png",
];
const manifest = { icon: "images/icon.png" };

function png(width: number, height: number): Uint8Array {
  const bytes = new Uint8Array(33);
  bytes.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const view = new DataView(bytes.buffer);
  view.setUint32(8, 13);
  bytes.set([0x49, 0x48, 0x44, 0x52], 12);
  view.setUint32(16, width);
  view.setUint32(20, height);
  return bytes;
}

function reader(files: Record<string, Uint8Array | string>) {
  return (path: string) => {
    const file = files[path];
    return typeof file === "string" ? new TextEncoder().encode(file) : file;
  };
}

const goodIcon = { "images/icon.png": png(128, 128) };

describe("the package check (REQ-0926)", () => {
  it("passes a package with the client and the server only", () => {
    expect(packageProblems(clean, manifest, reader(goodIcon))).toEqual([]);
  });

  it("fails on a .jar", () => {
    expect(
      packageProblems([...clean, "extension/lib/debugger.jar"], manifest, reader(goodIcon)),
    ).toEqual(["lib/debugger.jar is a Java archive"]);
  });

  it("fails on a bundled Java runtime", () => {
    expect(
      packageProblems([...clean, "extension/jre/bin/java"], manifest, reader(goodIcon)),
    ).toHaveLength(1);
    expect(
      packageProblems([...clean, "extension/jdk/bin/java.exe"], manifest, reader(goodIcon)),
    ).toHaveLength(1);
  });

  it("fails on an extension dependency or an extension pack", () => {
    expect(
      packageProblems(
        clean,
        { ...manifest, extensionDependencies: ["vscjava.vscode-java-debug"] },
        reader(goodIcon),
      ),
    ).toEqual(["package.json declares extensionDependencies"]);
    expect(
      packageProblems(clean, { ...manifest, extensionPack: ["redhat.java"] }, reader(goodIcon)),
    ).toEqual(["package.json declares extensionPack"]);
  });
});

describe("the icon check (REQ-0958)", () => {
  it("reports a missing icon", () => {
    expect(packageProblems(clean, {}, reader(goodIcon))).toEqual(["package.json declares no icon"]);
    expect(packageProblems(clean.slice(0, 3), manifest, reader(goodIcon))).toEqual([
      "images/icon.png is missing from the package",
    ]);
  });

  it("reports an SVG icon", () => {
    expect(packageProblems(clean, { icon: "images/icon.svg" }, reader(goodIcon))).toEqual([
      "images/icon.svg is an SVG icon",
    ]);
  });

  it("reports an icon below 128 by 128 pixels", () => {
    expect(packageProblems(clean, manifest, reader({ "images/icon.png": png(127, 256) }))).toEqual([
      "images/icon.png is 127x256, below 128x128",
    ]);
  });

  it("reports a file that is not a PNG", () => {
    expect(packageProblems(clean, manifest, reader({ "images/icon.png": "GIF89a" }))).toEqual([
      "images/icon.png is not a PNG image",
    ]);
  });

  it("reads the size from the IHDR chunk", () => {
    expect(pngSize(png(300, 200))).toEqual({ width: 300, height: 200 });
  });
});

describe("the SVG image check (REQ-0959)", () => {
  const withDocs = (docs: Record<string, string>) =>
    packageProblems(
      [...clean, ...Object.keys(docs).map((d) => `extension/${d}`)],
      manifest,
      reader({ ...goodIcon, ...docs }),
    );
  const readme = (text: string) => withDocs({ "README.md": text });
  const untrusted = (url: string) => [`README.md is an SVG image from an untrusted source: ${url}`];

  it("reports an untrusted SVG in the README and the CHANGELOG", () => {
    expect(
      withDocs({
        "README.md": "![logo](https://example.com/logo.svg)",
        "CHANGELOG.md": '<img src="https://cdn.example.org/a.svg?x=1" alt="a">',
      }),
    ).toEqual([
      ...untrusted("https://example.com/logo.svg"),
      "CHANGELOG.md is an SVG image from an untrusted source: https://cdn.example.org/a.svg?x=1",
    ]);
  });

  it("reports every form of image vsce refuses", () => {
    const url = "https://example.com/logo.svg";
    expect(readme(`![logo][l]\n\n[l]: ${url}`)).toEqual(untrusted(url));
    expect(readme(`![logo]\n\n[logo]: ${url}`)).toEqual(untrusted(url));
    expect(readme(`<img src=${url}>`)).toEqual(untrusted(url));
    expect(readme(`![a [b] c](${url})`)).toEqual(untrusted(url));
    expect(readme("https://example.com/logo%2Esvg".replace(/^/, "![x](") + ")")).toEqual(
      untrusted(url),
    );
    expect(readme('<svg width="1"></svg>')).toEqual(["README.md is an inline SVG element"]);
    expect(readme('<img src="data:image/svg+xml;base64,PHN2Zz4=">')).toEqual([
      "README.md is not an HTTPS image: data:image/svg+xml;base64,PHN2Zz4=",
    ]);
    expect(readme("![b](images/b.svg)")).toEqual([
      "README.md is not a valid image source: images/b.svg",
    ]);
    expect(readme("![a](http://img.shields.io/a.svg)")).toEqual([
      "README.md is not an HTTPS image: http://img.shields.io/a.svg",
    ]);
  });

  it("compares the host with its port", () => {
    expect(readme("![a](https://img.shields.io:8443/a.svg)")).toEqual(
      untrusted("https://img.shields.io:8443/a.svg"),
    );
  });

  it("reports a github.com SVG that is not a workflow badge", () => {
    expect(readme("![a](https://github.com/o/r/raw/main/logo.svg)")).toEqual(
      untrusted("https://github.com/o/r/raw/main/logo.svg"),
    );
  });

  it("allows trusted badges, GitHub workflow badges and raster images", () => {
    expect(
      readme(
        [
          "![ci](https://img.shields.io/badge/build-passing-green.svg)",
          "![m](https://vsmarketplacebadges.dev/version/vlie.vlie.svg)",
          "![w](https://github.com/o/r/actions/workflows/ci.yml/badge.svg)",
          "![p](https://example.com/p.png)",
        ].join("\n\n"),
      ),
    ).toEqual([]);
  });

  it("ignores SVGs that are never rendered as images", () => {
    expect(
      readme(
        [
          "`![a](https://example.com/a.svg)`",
          "<!-- ![a](https://example.com/a.svg) -->",
          '<img data-src="https://example.com/a.svg" src="https://example.com/a.png">',
        ].join("\n\n"),
      ),
    ).toEqual([]);
  });
});
