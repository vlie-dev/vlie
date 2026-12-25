// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFile } from "node:child_process";
import { readFile } from "node:fs/promises";
import { isAbsolute, posix, win32, dirname, join } from "node:path";

export type Source =
  | "setting"
  | "bundled"
  | "path"
  | "mise"
  | "aqua"
  | "Homebrew"
  | "Scoop"
  | "winget"
  | "Mason"
  | "cargo";
export type SourceMode = "auto" | "system" | "bundled";
export interface Candidate {
  source: Source;
  path: string;
}

export function engineName(platform: NodeJS.Platform): string {
  return platform === "win32" ? "vlied.exe" : "vlied";
}

export interface LookupInput {
  setting: string | undefined;
  extensionPath: string;
  envPath: string | undefined;
  platform: NodeJS.Platform;
  trusted?: boolean;
  source?: SourceMode;
  home?: string;
  env?: NodeJS.ProcessEnv;
  root?: string;
  remote?: string;
}

export function candidates(input: LookupInput): Candidate[] {
  const windows = input.platform === "win32";
  const path = windows ? win32 : posix;
  const exe = windows ? "vlie.exe" : "vlie";
  const found: Candidate[] = [];
  const setting = input.setting?.trim();
  if (setting) found.push({ source: "setting", path: setting });
  if (input.trusted && input.source !== "bundled") {
    const add = (source: Source, dir: string | undefined) => {
      if (!dir || !path.isAbsolute(dir)) return;
      const binary = path.join(dir, exe);
      const prior = found.find((candidate) => candidate.path === binary);
      if (prior) {
        if (prior.source === "path" && source !== "path") prior.source = source;
      } else {
        found.push({ source, path: binary });
      }
    };
    for (const dir of (input.envPath ?? "").split(path.delimiter)) add("path", dir);
    if (input.platform === "darwin") {
      add("Homebrew", "/opt/homebrew/bin");
      add("Homebrew", "/usr/local/bin");
    } else if (input.platform === "linux") {
      add("Homebrew", "/home/linuxbrew/.linuxbrew/bin");
    }
    const home = input.home;
    const env = input.env ?? {};
    if (home) {
      if (windows) {
        add("Scoop", path.join(env.SCOOP ?? path.join(home, "scoop"), "apps", "vlie", "current"));
        add(
          "winget",
          path.join(
            env.LOCALAPPDATA ?? path.join(home, "AppData", "Local"),
            "Microsoft",
            "WinGet",
            "Links",
          ),
        );
      }
      const data = env.XDG_DATA_HOME ?? path.join(home, ".local", "share");
      add("mise", path.join(env.MISE_DATA_DIR ?? path.join(data, "mise"), "shims"));
      add("aqua", path.join(env.AQUA_ROOT_DIR ?? path.join(data, "aquaproj-aqua"), "bin"));
      add("Mason", path.join(data, "nvim", "mason", "bin"));
      add("cargo", path.join(env.CARGO_HOME ?? path.join(home, ".cargo"), "bin"));
    }
  }
  if (input.source !== "system")
    found.push({ source: "bundled", path: path.join(input.extensionPath, "server", exe) });
  return found.filter(
    (candidate, index) => found.findIndex((other) => other.path === candidate.path) === index,
  );
}

async function hasConfig(root: string, names: string[]): Promise<boolean> {
  let directory = root;
  while (true) {
    for (const name of names) {
      try {
        if (/\bvlie\b/.test(await readFile(join(directory, name), "utf8"))) return true;
      } catch {
        /* absent */
      }
    }
    const parent = dirname(directory);
    if (parent === directory) return false;
    directory = parent;
  }
}

export type Which = (
  source: "mise" | "aqua",
  root: string,
  env: NodeJS.ProcessEnv | undefined,
) => Promise<string | undefined>;
const which: Which = async (source, root, env) => {
  const command = (program: string) =>
    new Promise<string | undefined>((resolve) => {
      execFile(program, ["which", "vlie"], { cwd: root, env, timeout: 5000 }, (error, stdout) =>
        resolve(error ? undefined : stdout.trim()),
      );
    });
  const programs: string[] = [source];
  const home = env?.HOME ?? env?.USERPROFILE;
  if (process.platform !== "win32") {
    programs.push(
      `/opt/homebrew/bin/${source}`,
      `/usr/local/bin/${source}`,
      `/home/linuxbrew/.linuxbrew/bin/${source}`,
    );
    if (home)
      programs.push(join(home, ".local", "bin", source), join(home, ".cargo", "bin", source));
  }
  if (source === "aqua") {
    const data = env?.XDG_DATA_HOME ?? (home ? join(home, ".local", "share") : undefined);
    const aqua = env?.AQUA_ROOT_DIR ?? (data ? join(data, "aquaproj-aqua") : undefined);
    if (aqua && isAbsolute(aqua))
      programs.push(join(aqua, "bin", process.platform === "win32" ? "aqua.exe" : "aqua"));
  }
  for (const program of programs) {
    const path = await command(program);
    if (path && isAbsolute(path)) return path;
  }
  return undefined;
};

/** Resolve manager shims to the actual installed pair in the user's global context. */
export async function systemCandidate(
  candidate: Candidate,
  input: LookupInput,
  resolveTool: Which = which,
): Promise<Candidate> {
  if (input.home && (candidate.source === "mise" || candidate.source === "aqua")) {
    const path = await resolveTool(candidate.source, input.home, input.env);
    if (path && isAbsolute(path)) return { ...candidate, path };
  }
  return candidate;
}

export async function projectCandidates(
  input: LookupInput,
  resolveTool: Which = which,
): Promise<Candidate[]> {
  if (!input.trusted || input.source === "bundled" || !input.root) return [];
  const root = input.root;
  const result: Candidate[] = [];
  for (const [source, names] of [
    ["mise", ["mise.toml", ".mise.toml", ".tool-versions"]],
    ["aqua", ["aqua.yaml", "aqua.yml", ".aqua.yaml", ".aqua.yml"]],
  ] as const) {
    if (!(await hasConfig(root, [...names]))) continue;
    const path = await resolveTool(source, root, input.env);
    if (path && isAbsolute(path)) result.push({ source, path });
  }
  return result;
}
