// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Fails when the package bundles a Java runtime, a .jar or another extension
// (REQ-0926), lacks a PNG icon of at least 128 by 128 pixels (REQ-0958), or
// embeds an SVG image from an untrusted source in its README or CHANGELOG
// (REQ-0959). Run with no arguments, it lists the package `vsce` would build.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { marked } from "marked";
import { parse } from "parse5";
import type { DefaultTreeAdapterMap } from "parse5";

interface Manifest {
  icon?: string;
  extensionDependencies?: string[];
  extensionPack?: string[];
}

const MIN_ICON_SIZE = 128;
const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

/** The SVG hosts of `vsce`'s `TrustedSVGSources`, matched against the URL host (port included). */
const TRUSTED_SVG_HOSTS = new Set([
  "api.travis-ci.com",
  "app.fossa.io",
  "badge.buildkite.com",
  "badge.fury.io",
  "badgen.net",
  "badges.frapsoft.com",
  "badges.gitter.im",
  "cdn.travis-ci.com",
  "ci.appveyor.com",
  "circleci.com",
  "cla.opensource.microsoft.com",
  "codacy.com",
  "codeclimate.com",
  "codecov.io",
  "coveralls.io",
  "david-dm.org",
  "deepscan.io",
  "dev.azure.com",
  "docs.rs",
  "flat.badgen.net",
  "gitlab.com",
  "godoc.org",
  "goreportcard.com",
  "img.shields.io",
  "isitmaintained.com",
  "marketplace.visualstudio.com",
  "nodesecurity.io",
  "opencollective.com",
  "snyk.io",
  "travis-ci.com",
  "visualstudio.com",
  "vsmarketplacebadges.dev",
]);

/** GitHub serves trusted SVG badges only for workflow status. */
const GITHUB_WORKFLOW_BADGE =
  /^https:\/\/github\.com\/[^/]+\/[^/]+\/(actions\/)?workflows\/.*badge\.svg/;

/** Reads a file of the package by its path relative to the extension root. */
export type ReadPackageFile = (path: string) => Uint8Array | undefined;

/** The width and height in the IHDR chunk, or undefined when `bytes` is not a PNG. */
export function pngSize(bytes: Uint8Array): { width: number; height: number } | undefined {
  if (bytes.length < 24 || PNG_SIGNATURE.some((byte, i) => bytes[i] !== byte)) {
    return undefined;
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (view.getUint32(12) !== 0x49484452) {
    return undefined;
  }
  return { width: view.getUint32(16), height: view.getUint32(20) };
}

function iconProblems(files: string[], manifest: Manifest, read: ReadPackageFile): string[] {
  const icon = manifest.icon?.replace(/^\.\//, "");
  if (!icon) {
    return ["package.json declares no icon"];
  }
  if (icon.toLowerCase().endsWith(".svg")) {
    return [`${icon} is an SVG icon`];
  }
  if (!files.includes(icon)) {
    return [`${icon} is missing from the package`];
  }
  const size = pngSize(read(icon) ?? new Uint8Array());
  if (!size) {
    return [`${icon} is not a PNG image`];
  }
  if (size.width < MIN_ICON_SIZE || size.height < MIN_ICON_SIZE) {
    return [`${icon} is ${size.width}x${size.height}, below ${MIN_ICON_SIZE}x${MIN_ICON_SIZE}`];
  }
  return [];
}

function isTrustedHost(url: URL): boolean {
  return TRUSTED_SVG_HOSTS.has(url.host.toLowerCase()) || GITHUB_WORKFLOW_BADGE.test(url.href);
}

/** The reason `vsce` would refuse the image `src`, or undefined when it accepts it. */
function imageProblem(src: string): string | undefined {
  let decoded: string;
  let url: URL;
  try {
    decoded = decodeURI(src);
    url = new URL(decoded);
  } catch {
    return `is not a valid image source: ${src}`;
  }
  if (url.protocol !== "https:") {
    return `is not an HTTPS image: ${decoded}`;
  }
  if (/\.svg$/i.test(url.pathname) && !isTrustedHost(url)) {
    return `is an SVG image from an untrusted source: ${decoded}`;
  }
  return undefined;
}

/** Walks the HTML that `vsce` renders from `markdown` and lists each image and inline SVG problem. */
function documentProblems(markdown: string): string[] {
  const problems: string[] = [];
  const nodes: DefaultTreeAdapterMap["node"][] = [parse(marked.parse(markdown, { async: false }))];
  while (nodes.length > 0) {
    const node = nodes.pop() as DefaultTreeAdapterMap["node"];
    if ("tagName" in node) {
      if (node.tagName === "svg") {
        problems.push("is an inline SVG element");
      } else if (node.tagName === "img") {
        const src = node.attrs.find((attribute) => attribute.name === "src")?.value;
        const problem = src ? imageProblem(src) : "is an image without a source";
        if (problem) {
          problems.push(problem);
        }
      }
    }
    const children =
      "content" in node ? node.content.childNodes : "childNodes" in node ? node.childNodes : [];
    nodes.push(...[...children].reverse());
  }
  return problems;
}

function svgProblems(files: string[], read: ReadPackageFile): string[] {
  const problems: string[] = [];
  for (const doc of ["README.md", "CHANGELOG.md"]) {
    const bytes = files.includes(doc) ? read(doc) : undefined;
    if (bytes) {
      for (const problem of documentProblems(new TextDecoder().decode(bytes))) {
        problems.push(`${doc} ${problem}`);
      }
    }
  }
  return problems;
}

/**
 * Each reason the file list or the manifest breaks REQ-0926, REQ-0958 or
 * REQ-0959. `files` are package paths relative to the extension root.
 */
export function packageProblems(
  rawFiles: string[],
  manifest: Manifest,
  read: ReadPackageFile = () => undefined,
): string[] {
  const files = rawFiles.map((file) => file.replace(/^extension\//, ""));
  const problems: string[] = [];
  for (const file of files) {
    if (file.toLowerCase().endsWith(".jar")) {
      problems.push(`${file} is a Java archive`);
    } else if (/(^|\/)(jre|jdk)[^/]*\/bin\/java(\.exe)?$/i.test(file)) {
      problems.push(`${file} is a Java runtime`);
    }
  }
  if (manifest.extensionDependencies?.length) {
    problems.push("package.json declares extensionDependencies");
  }
  if (manifest.extensionPack?.length) {
    problems.push("package.json declares extensionPack");
  }
  problems.push(...iconProblems(files, manifest, read), ...svgProblems(files, read));
  return problems;
}

if (import.meta.main) {
  const root = resolve(import.meta.dirname, "..");
  const listed = execFileSync(
    process.execPath,
    [join(root, "node_modules/@vscode/vsce/vsce"), "ls", "--no-dependencies"],
    {
      cwd: root,
      encoding: "utf8",
    },
  );
  const manifest = JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as Manifest;
  const read: ReadPackageFile = (path) => {
    try {
      return readFileSync(join(root, path));
    } catch {
      return undefined;
    }
  };
  const problems = packageProblems(listed.split(/\r?\n/).filter(Boolean), manifest, read);
  if (problems.length > 0) {
    console.error(problems.join("\n"));
    process.exit(1);
  }
}
