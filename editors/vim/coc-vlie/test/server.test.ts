// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFile } from "node:child_process";
import { createServer } from "node:http";
import { createServer as createSecureServer } from "node:https";
import { connect, type Socket } from "node:net";
import { promisify } from "node:util";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readFile, readdir, rm, stat, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  type Effects,
  type LookupInput,
  archiveName,
  archivePlatform,
  cachedBinary,
  installRelease,
  locateServer,
  missingServerMessage,
  parseChecksum,
  realEffects,
  releaseUrl,
  serverEnv,
  verifyChecksum,
} from "../src/server.ts";

const VERSION = "0.0.1";
const ARCHIVE = archiveName(VERSION, "linux-x64-glibc");

let storage: string;
beforeEach(async () => {
  storage = await mkdtemp(join(tmpdir(), "coc-vlie-"));
});
afterEach(async () => {
  await rm(storage, { recursive: true, force: true });
});

function input(overrides: Partial<LookupInput> = {}): LookupInput {
  return {
    setting: undefined,
    version: VERSION,
    download: true,
    storage,
    platform: "linux",
    arch: "x64",
    libc: "glibc",
    envPath: "/usr/bin:/opt/bin",
    trusted: true,
    ...overrides,
  };
}

/** Effects over a map of runnable binaries and downloadable files. */
function effects(options: {
  runs?: Record<string, string>;
  files?: Record<string, Uint8Array | string>;
  engines?: string[];
}): Effects & { downloads: string[]; probed: string[] } {
  const output = (line: string) => {
    const version = /^vlie (\S+)$/.exec(line.trim())?.[1];
    return version
      ? JSON.stringify({
          name: "vlie",
          version,
          editor_protocol: 2,
          editor_features: { protocol: 2 },
          daemon_state: "none",
        })
      : line;
  };
  const downloads: string[] = [];
  const probed: string[] = [];
  return {
    downloads,
    probed,
    async probe(path) {
      probed.push(path);
      if (options.runs?.[path] !== undefined) {
        return output(options.runs[path]);
      }
      try {
        const content = await readFile(path, "utf8");
        const other = /^#!(vlie \S+)$/.exec(content)?.[1];
        return content.startsWith("#!") ? output(`${other ?? `vlie ${VERSION}`}\n`) : undefined;
      } catch {
        return undefined;
      }
    },
    download(url) {
      downloads.push(url);
      const body = options.files?.[url];
      if (body === undefined) {
        return Promise.reject(new Error(`GET ${url} answered 404.`));
      }
      return Promise.resolve(typeof body === "string" ? new TextEncoder().encode(body) : body);
    },
    async hasEngine(path, windows) {
      return (
        (options.engines ?? Object.keys(options.runs ?? {})).includes(path) ||
        realEffects.hasEngine(path, windows)
      );
    },
    async extract(_archive, files, into) {
      for (const file of files) {
        await writeFile(join(into, file), "#!/bin/sh\necho vlie\n");
      }
    },
  };
}

function release(bytes = "archive bytes"): Record<string, string> {
  const digest = createHash("sha256").update(bytes).digest("hex");
  return {
    [releaseUrl(VERSION, ARCHIVE)]: bytes,
    [releaseUrl(VERSION, `${ARCHIVE}.sha256`)]: `${digest}  ${ARCHIVE}\n`,
  };
}

describe("release archives", () => {
  it("maps each supported platform to the release's archive name", () => {
    expect(archivePlatform("linux", "x64", "glibc")).toBe("linux-x64-glibc");
    expect(archivePlatform("linux", "arm64", "musl")).toBe("linux-arm64-musl");
    expect(archivePlatform("darwin", "arm64", undefined)).toBe("darwin-arm64");
    expect(archivePlatform("win32", "x64", undefined)).toBe("win32-x64");
    expect(archiveName("1.2.3", "win32-arm64")).toBe("vlie-1.2.3-win32-arm64.zip");
    expect(archiveName("1.2.3", "darwin-x64")).toBe("vlie-1.2.3-darwin-x64.tar.gz");
  });

  it("has no archive for other platforms or architectures", () => {
    expect(archivePlatform("freebsd", "x64", undefined)).toBeUndefined();
    expect(archivePlatform("linux", "ia32", "glibc")).toBeUndefined();
  });

  it("names the release by its tag, never the latest", () => {
    expect(releaseUrl("1.2.3", "x.tar.gz")).toBe(
      "https://github.com/vlie-dev/vlie/releases/download/v1.2.3/x.tar.gz",
    );
  });

  it("reads a digest from a sha256sum sidecar", () => {
    const digest = "a".repeat(64);
    expect(parseChecksum(`${digest}  a.tar.gz\n`, "a.tar.gz")).toBe(digest);
    expect(parseChecksum(`${digest} *a.tar.gz\n`, "a.tar.gz")).toBe(digest);
    expect(parseChecksum(`${digest}  b.tar.gz\n`, "a.tar.gz")).toBeUndefined();
  });

  it("refuses bytes whose digest differs", () => {
    const sidecar = `${"0".repeat(64)}  a.tar.gz\n`;
    expect(() => verifyChecksum(new Uint8Array([1]), sidecar, "a.tar.gz")).toThrow(/SHA-256/);
    expect(() => verifyChecksum(new Uint8Array([1]), "", "a.tar.gz")).toThrow(/no digest/);
  });
});

describe("locateServer", () => {
  it("prefers the user's path over everything", async () => {
    const fx = effects({ runs: { "/mine/vlie": "vlie 1.1.0-beta\n" }, files: release() });
    const { found } = await locateServer(input({ setting: "/mine/vlie" }), fx);
    expect(found).toMatchObject({ source: "setting", path: "/mine/vlie", version: "1.1.0-beta" });
    expect(fx.downloads).toEqual([]);
  });

  it("skips a setting that doesn't run and names it", async () => {
    const fx = effects({ files: release() });
    const { found, tried } = await locateServer(input({ setting: "/nope/vlie" }), fx);
    expect(tried[0]).toEqual({ source: "setting", path: "/nope/vlie", reason: "doesn't run" });
    expect(found?.source).toBe("release");
  });

  it("downloads the matching release, verifies it, and caches it", async () => {
    const fx = effects({ files: release() });
    const { found } = await locateServer(input(), fx);
    const cached = cachedBinary(storage, VERSION, "linux-x64-glibc");
    expect(found).toMatchObject({ source: "release", path: cached, version: VERSION });
    expect(fx.downloads).toEqual([
      releaseUrl(VERSION, ARCHIVE),
      releaseUrl(VERSION, `${ARCHIVE}.sha256`),
    ]);
    expect((await stat(cached)).mode & 0o111).not.toBe(0);
  });

  it("installs the bundled pair with downloads disabled", async () => {
    const bundle = join(storage, "bundle");
    await mkdir(bundle);
    const files = release();
    for (const name of [ARCHIVE, `${ARCHIVE}.sha256`]) {
      await writeFile(join(bundle, name), files[releaseUrl(VERSION, name)]!);
    }
    const fx = effects({});
    const { found } = await locateServer(input({ bundle, download: false }), fx);
    expect(found?.source).toBe("release");
    expect(fx.downloads).toEqual([]);
    const cached = cachedBinary(storage, VERSION, "linux-x64-glibc");
    expect((await stat(join(dirname(cached), "vlied"))).mode & 0o111).not.toBe(0);
  });

  it("skips a client without a sibling from both user settings and PATH", async () => {
    const fx = effects({
      runs: { "/mine/vlie": `vlie ${VERSION}`, "/usr/bin/vlie": `vlie ${VERSION}` },
      engines: [],
    });
    const { found, tried } = await locateServer(
      input({ setting: "/mine/vlie", download: false }),
      fx,
    );
    expect(found).toBeUndefined();
    expect(
      tried.filter(({ reason }) => reason === "has no sibling engine").map(({ source }) => source),
    ).toEqual(["setting", "path"]);
  });

  it.skipIf(process.platform === "win32").each([
    ["linux", "vlie", "vlied"],
    ["win32", "vlie.exe", "vlied.exe"],
  ] as const)(
    "looks for the engine on the correct side of a %s client symlink",
    async (platform, clientName, engineName) => {
      const installed = join(storage, "installed");
      await mkdir(installed);
      await writeFile(join(installed, clientName), `#!vlie ${VERSION}`);
      await writeFile(join(installed, engineName), "");
      const link = join(storage, clientName);
      await symlink(join(installed, clientName), link);
      const lookup = input({ platform, setting: link, download: false, envPath: undefined });
      const fx = effects({});

      if (platform === "win32") {
        const result = await locateServer(lookup, fx);
        expect(result.found).toBeUndefined();
        expect(result.tried[0]?.reason).toBe("has no sibling engine");
        await writeFile(join(storage, engineName), "");
      }
      expect((await locateServer(lookup, fx)).found?.path).toBe(link);
    },
  );

  it("uses the cache offline, without downloading", async () => {
    await locateServer(input(), effects({ files: release() }));
    const offline = effects({});
    const { found } = await locateServer(input(), offline);
    expect(found?.source).toBe("release");
    expect(offline.downloads).toEqual([]);
  });

  it("prefers PATH before downloading the release", async () => {
    const fx = effects({ runs: { "/opt/bin/vlie": `vlie ${VERSION}\n` } });
    const { found, tried } = await locateServer(input(), fx);
    expect(found).toMatchObject({ source: "path", path: "/opt/bin/vlie", version: VERSION });
    expect(tried.some((t) => t.source === "release")).toBe(false);
  });

  it("prefers a system candidate with an existing daemon", async () => {
    const running = JSON.stringify({
      name: "vlie",
      version: "0.6.1",
      editor_protocol: 2,
      editor_features: { protocol: 2 },
      daemon_state: "local",
    });
    const fx = effects({
      runs: { "/usr/bin/vlie": `vlie ${VERSION}`, "/opt/bin/vlie": running },
      files: release(),
    });
    const { found } = await locateServer(input(), fx);
    expect(found?.path).toBe("/opt/bin/vlie");
    expect(fx.downloads).toEqual([]);
  });

  it("skips incompatible system protocol and falls back to release", async () => {
    const old = JSON.stringify({
      name: "vlie",
      version: "9.0.0",
      editor_protocol: 1,
      editor_features: { protocol: 1 },
    });
    const fx = effects({ runs: { "/usr/bin/vlie": old }, files: release() });
    const result = await locateServer(input(), fx);
    expect(result.found?.source).toBe("release");
    expect(result.tried).toContainEqual({
      source: "path",
      path: "/usr/bin/vlie",
      reason: "incompatible protocol 1",
    });
    const remote = await locateServer(input({ remote: "remote:123" }), fx);
    expect(remote.found?.path).toBe("/usr/bin/vlie");
  });

  it("does not probe system candidates without trust or in bundled mode", async () => {
    for (const options of [{ trusted: false }, { source: "bundled" as const }]) {
      const fx = effects({ runs: { "/usr/bin/vlie": `vlie ${VERSION}` }, files: release() });
      expect((await locateServer(input(options), fx)).found?.source).toBe("release");
      expect(fx.probed).not.toContain("/usr/bin/vlie");
    }
    const fx = effects({ files: release() });
    expect((await locateServer(input({ source: "system" }), fx)).found).toBeUndefined();
    expect(fx.downloads).toEqual([]);
  });

  it.each([
    ["mise", "mise.toml"],
    ["aqua", "aqua.yaml"],
  ])("prefers a %s project pin to a running system daemon", async (tool, file) => {
    await writeFile(join(storage, file), "vlie");
    const pin = join(storage, "vlie");
    const running = JSON.stringify({
      name: "vlie",
      version: VERSION,
      editor_protocol: 2,
      editor_features: { protocol: 2 },
      daemon_state: "local",
    });
    const fx = effects({
      runs: { [pin]: `vlie ${VERSION}`, "/usr/bin/vlie": running },
      files: release(),
    });
    fx.resolveTool = (name, root) =>
      Promise.resolve(name === tool && root === storage ? pin : undefined);
    expect((await locateServer(input({ root: storage }), fx)).found?.path).toBe(pin);
    expect(fx.downloads).toEqual([]);
  });
  it("accepts remote state obtained from user configuration", async () => {
    const remote = JSON.stringify({
      name: "vlie",
      version: VERSION,
      editor_protocol: 1,
      editor_features: { protocol: 1 },
      daemon_state: "remote",
    });
    const fx = effects({ runs: { "/usr/bin/vlie": remote } });
    expect((await locateServer(input(), fx)).found?.daemon).toBe("remote");
    expect(fx.downloads).toEqual([]);
  });
  it("never installs a release whose checksum differs", async () => {
    const files = release();
    files[releaseUrl(VERSION, `${ARCHIVE}.sha256`)] = `${"f".repeat(64)}  ${ARCHIVE}\n`;
    const { found, tried } = await locateServer(input(), effects({ files }));
    expect(found).toBeUndefined();
    expect(tried.find((t) => t.source === "release")?.reason).toMatch(/SHA-256/);
    await expect(readdir(join(storage, "server", VERSION))).resolves.toEqual([]);
  });

  it("downloads nothing when downloads are off", async () => {
    const fx = effects({ files: release() });
    const { found, tried } = await locateServer(input({ download: false }), fx);
    expect(found).toBeUndefined();
    expect(fx.downloads).toEqual([]);
    expect(tried.find((t) => t.source === "release")?.reason).toMatch(
      /downloads are off|no working cached copy/,
    );
  });

  it.each([
    ["is valid but has no engine", `#!vlie ${VERSION}`],
    ["doesn't run", "truncated"],
    ["is another version", "#!vlie 0.0.2"],
  ])("replaces a cached binary that %s, once", async (_, content) => {
    const cached = cachedBinary(storage, VERSION, "linux-x64-glibc");
    await mkdir(dirname(cached), { recursive: true });
    await writeFile(cached, content);

    const first = effects({ files: release() });
    const { found } = await locateServer(input(), first);
    expect(found).toMatchObject({ source: "release", path: cached, version: VERSION });
    expect(first.downloads).toHaveLength(2);
    await expect(readFile(cached, "utf8")).resolves.toMatch(/^#!\/bin\/sh/);

    const second = effects({ files: release() });
    await expect(locateServer(input(), second)).resolves.toMatchObject({ found });
    expect(second.downloads).toEqual([]);
  });

  it("reports an unsupported platform and still tries PATH", async () => {
    const fx = effects({ runs: { "/usr/bin/vlie": `vlie ${VERSION}\n` } });
    const { found, tried } = await locateServer(input({ platform: "freebsd" }), fx);
    expect(found?.source).toBe("path");
    expect(tried.some((t) => t.source === "release")).toBe(false);
  });

  it("skips a binary that doesn't print its version line", async () => {
    const fx = effects({ runs: { "/usr/bin/vlie": "something else\n" } });
    const { found, tried } = await locateServer(input({ download: false }), fx);
    expect(found).toBeUndefined();
    expect(tried.find((t) => t.path === "/usr/bin/vlie")?.reason).toMatch(
      /invalid version inspection/,
    );
  });

  it("finds nothing and lists every place searched", async () => {
    const { found, tried } = await locateServer(input({ setting: "/x/vlie" }), effects({}));
    expect(found).toBeUndefined();
    const message = missingServerMessage(tried, VERSION);
    expect(message).toContain("/x/vlie");
    expect(message).toContain("/usr/bin/vlie");
    expect(message).toContain(`releases/tag/v${VERSION}`);
  });
});

describe("installRelease", () => {
  it("leaves no cached client when extraction supplies no engine", async () => {
    const fx = effects({ files: release() });
    fx.extract = async (_archive, _files, into) => writeFile(join(into, "vlie"), "client");
    await expect(installRelease(storage, VERSION, "linux-x64-glibc", fx)).rejects.toThrow(
      /no sibling engine/,
    );
    await expect(readdir(join(storage, "server", VERSION))).resolves.toEqual([]);
  });

  it("rejects a binary of another version and leaves nothing cached", async () => {
    const fx = effects({ files: release() });
    fx.probe = () =>
      Promise.resolve(
        JSON.stringify({
          name: "vlie",
          version: "0.0.2",
          editor_protocol: 2,
          editor_features: { protocol: 2 },
        }),
      );
    await expect(installRelease(storage, VERSION, "linux-x64-glibc", fx)).rejects.toThrow(
      /doesn't print/,
    );
    await expect(stat(cachedBinary(storage, VERSION, "linux-x64-glibc"))).rejects.toThrow();
    await expect(readdir(join(storage, "server", VERSION))).resolves.toEqual([]);
  });
});

describe("serverEnv", () => {
  it("adds string entries to the editor's environment and ignores the rest", () => {
    expect(serverEnv({ A: "1" }, { VLIE_LOG: "debug", N: 3 })).toEqual({
      A: "1",
      VLIE_LOG: "debug",
    });
    expect(serverEnv({ A: "1" }, ["x"])).toEqual({ A: "1" });
  });
});

/** A proxy that needs a password, in front of a server with `certificate`. */
async function privateNetwork(certificate: { key: Buffer; cert: Buffer }) {
  const server = createSecureServer(certificate, (request, response) => response.end(request.url));
  const proxy = createServer();
  const sockets: Socket[] = [];
  proxy.on("connect", (request, client: Socket) => {
    sockets.push(client);
    client.on("error", () => client.destroy());
    const login = `Basic ${Buffer.from("proxy-user:pr0xy-s3cret").toString("base64")}`;
    if (request.headers["proxy-authorization"] !== login) {
      client.end("HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n");
      return;
    }
    const upstream = connect(portOf(server), "127.0.0.1", () => {
      client.write("HTTP/1.1 200 Connection Established\r\n\r\n");
      upstream.pipe(client);
      client.pipe(upstream);
    });
    sockets.push(upstream);
    upstream.on("error", () => upstream.destroy());
  });
  for (const listener of [server, proxy]) {
    await new Promise<void>((listening) => listener.listen(0, "127.0.0.1", listening));
  }
  return {
    proxy: portOf(proxy),
    close() {
      sockets.forEach((socket) => socket.destroy());
      server.closeAllConnections();
      server.close();
      proxy.close();
    },
  };
}

function portOf(server: { address(): unknown }) {
  return (server.address() as { port: number }).port;
}

/** Runs `body` with `variables` over this process's environment. */
async function withEnvironment(variables: Record<string, string>, body: () => Promise<void>) {
  const before = { ...process.env };
  Object.assign(process.env, variables);
  try {
    await body();
  } finally {
    for (const name of Object.keys(variables)) {
      const value = before[name];
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    }
  }
}

describe.skipIf(process.platform === "win32")("the release download", () => {
  it("goes through a proxy with a password, trusting the certificate store", async () => {
    const dir = await mkdtemp(join(tmpdir(), "coc-vlie-tls-"));
    const run = promisify(execFile);
    await run("openssl", [
      ...["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2"],
      ...["-subj", "/CN=release.vlie.test", "-addext", "subjectAltName=DNS:release.vlie.test"],
      ...["-keyout", join(dir, "key.pem"), "-out", join(dir, "cert.pem")],
    ]);
    const network = await privateNetwork({
      key: await readFile(join(dir, "key.pem")),
      cert: await readFile(join(dir, "cert.pem")),
    });
    const url = "https://release.vlie.test/archive";
    const proxy = (password: string) => `http://proxy-user:${password}@127.0.0.1:${network.proxy}`;
    const store = join(dir, "cert.pem");
    try {
      await withEnvironment(
        { https_proxy: proxy("pr0xy-s3cret"), no_proxy: "", CURL_CA_BUNDLE: store },
        async () => {
          const bytes = await realEffects.download(url);
          expect(new TextDecoder().decode(bytes)).toBe("/archive");
        },
      );
      // Without the authority in the store, and with a wrong password.
      const rejected: Record<string, string>[] = [
        { https_proxy: proxy("pr0xy-s3cret"), no_proxy: "" },
        { https_proxy: proxy("wr0ng-s3cret"), no_proxy: "", CURL_CA_BUNDLE: store },
      ];
      for (const variables of rejected) {
        await withEnvironment(variables, async () => {
          const error = await realEffects.download(url).then(
            () => "",
            (reason: unknown) => String(reason),
          );
          expect(error).toContain("curl");
          expect(error).not.toContain("s3cret");
        });
      }
    } finally {
      network.close();
      await rm(dir, { recursive: true, force: true });
    }
  });
});
