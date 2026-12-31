// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Builds one unpublished package on this machine (REQ-0962).
//
//   node scripts/package-local.ts [--server <vlie>] [--out <dir>]
//
// With --server it bundles that binary and the `vlied` beside it for this
// machine's platform, once its `vlie version` matches the extension's version
// (REQ-0963). Without it, it builds the fallback package, which finds `vlie`
// on PATH or through vlie.server.path. It publishes nothing.
import { execFileSync } from "node:child_process";
import {
  chmodSync,
  closeSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  openSync,
  readFileSync,
  realpathSync,
  rmSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { parseArgs } from "node:util";
import {
  PLATFORMS,
  SERVER_NOTICES,
  binaryName,
  bundle,
  engineName,
  packageVersion,
  type Platform,
} from "./release-assets.ts";

/** This machine's package target, as Visual Studio Code names it. */
export function localPlatform(platform: string, arch: string, alpine: boolean): Platform {
  const target = `${alpine ? "alpine" : platform}-${arch}`;
  const known = PLATFORMS.find((p) => p === target);
  if (!known) {
    throw new Error(`Vlie publishes no server for ${platform}-${arch}.`);
  }
  return known;
}

/** Rust target used by the native binary for this extension platform. */
export function rustTarget(platform: Platform): string {
  const [os, arch] = platform.split("-");
  const cpu = arch === "x64" ? "x86_64" : "aarch64";
  const suffix = {
    win32: "pc-windows-msvc",
    linux: "unknown-linux-gnu",
    alpine: "unknown-linux-musl",
    darwin: "apple-darwin",
  }[os as "win32" | "linux" | "alpine" | "darwin"];
  return `${cpu}-${suffix}`;
}

/** The local package's file name; `-local` is only in the name, never in the version. */
export function localPackageName(version: string, platform: Platform | undefined): string {
  return platform ? `vlie-${version}-${platform}-local.vsix` : `vlie-${version}-local.vsix`;
}

/** Fails unless `vlie version` printed `vlie <version>` for the extension's own version. */
export function checkVersion(output: string, version: string): void {
  const line = output.trim();
  if (line === `vlie ${version}`) {
    return;
  }
  const printed = /^vlie (\S+)$/.exec(line)?.[1];
  if (!printed) {
    throw new Error(`The binary printed ${JSON.stringify(line)}, not \`vlie <version>\`.`);
  }
  throw new Error(
    `The binary is vlie ${printed}, and the extension is ${version}. Bundle a vlie ${version}, or build the fallback package and set vlie.server.path.`,
  );
}

if (import.meta.main) {
  const root = resolve(import.meta.dirname, "..");
  const { values } = parseArgs({
    options: { server: { type: "string" }, out: { type: "string", default: "." } },
  });
  const { version, args: versionArgs } = packageVersion(root, true);
  const out = resolve(values.out);
  const serverDir = join(root, "server");
  try {
    mkdirSync(out, { recursive: true });
    let platform: Platform | undefined;
    if (values.server) {
      const server = realpathSync(values.server);
      checkVersion(execFileSync(server, ["version"], { encoding: "utf8" }), version);
      platform = localPlatform(process.platform, process.arch, existsSync("/etc/alpine-release"));
      const engine = join(dirname(server), engineName(platform));
      if (!existsSync(engine)) {
        throw new Error(
          `${engine} is missing. \`vlie\` runs the \`vlied\` beside it, so build both.`,
        );
      }
      const clientInfo = JSON.parse(
        execFileSync(server, ["version", "--json"], { encoding: "utf8" }),
      ) as {
        build_id?: unknown;
      };
      const engineBuild = execFileSync(engine, ["--build-id"], { encoding: "utf8" }).trim();
      if (!engineBuild || clientInfo.build_id !== engineBuild) {
        throw new Error(
          `${engine} reports build ${engineBuild}, expected ${String(clientInfo.build_id)}.`,
        );
      }
      rmSync(serverDir, { recursive: true, force: true });
      mkdirSync(serverDir);
      const notices = join(dirname(server), SERVER_NOTICES);
      const stagedNotices = join(serverDir, SERVER_NOTICES);
      if (existsSync(notices)) {
        copyFileSync(notices, stagedNotices);
      } else {
        const output = openSync(stagedNotices, "w");
        // CI names an xtask that is built already.
        const xtask = process.env.VLIE_XTASK
          ? [process.env.VLIE_XTASK]
          : ["cargo", "--locked", "xtask"];
        try {
          execFileSync(
            "mise",
            [
              "exec",
              "github:EmbarkStudios/cargo-about",
              "--",
              ...xtask,
              "server-notices",
              "--offline",
              "--target",
              rustTarget(platform),
            ],
            {
              cwd: resolve(root, "../.."),
              env: {
                ...process.env,
                CARGO_NET_OFFLINE: "true",
                MISE_ACTIVATE_AGGRESSIVE: "true",
                MISE_EXEC_AUTO_INSTALL: "false",
                MISE_OFFLINE: "true",
              },
              stdio: ["ignore", output, "inherit"],
            },
          );
        } finally {
          closeSync(output);
        }
      }
      if (!readFileSync(stagedNotices, "utf8").trim()) {
        throw new Error(`${SERVER_NOTICES} is empty.`);
      }
      for (const [from, name] of [
        [server, binaryName(platform)],
        [engine, engineName(platform)],
      ] as const) {
        const target = join(serverDir, name);
        copyFileSync(from, target);
        if (!platform.startsWith("win32")) {
          chmodSync(target, 0o755);
        }
      }
    } else {
      rmSync(serverDir, { recursive: true, force: true });
    }
    bundle(root);
    execFileSync("node", ["scripts/check-package.ts"], {
      cwd: root,
      stdio: "inherit",
      env: { ...process.env, npm_config_offline: "true" },
    });
    execFileSync(
      process.execPath,
      [
        join(root, "node_modules/@vscode/vsce/vsce"),
        "package",
        "--no-dependencies",
        ...versionArgs,
        ...(platform ? ["--target", platform] : []),
        "--out",
        join(out, localPackageName(version, platform)),
      ],
      {
        cwd: root,
        stdio: ["ignore", "inherit", "inherit"],
        env: { ...process.env, npm_config_offline: "true" },
      },
    );
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  } finally {
    rmSync(serverDir, { recursive: true, force: true });
  }
}
