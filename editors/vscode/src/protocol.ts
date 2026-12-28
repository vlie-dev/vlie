// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

export const minProtocol = 2;
export const maxProtocol = 11;

export const featureLists = [
  "requests",
  "serverRequests",
  "notifications",
  "commands",
  "settings",
  "initializationOptions",
  "uriSchemes",
] as const;
export type FeatureList = (typeof featureLists)[number];

function record(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}

export function compatible(protocol: unknown, min = minProtocol, max = maxProtocol): boolean {
  return (
    typeof protocol === "number" && Number.isInteger(protocol) && protocol >= min && protocol <= max
  );
}

export class Features {
  private readonly advertised: Record<string, unknown>;

  constructor(value: unknown) {
    this.advertised = record(value);
  }

  get protocol(): unknown {
    return this.advertised.protocol;
  }

  has(list: FeatureList, name: string): boolean {
    const values = this.advertised[list];
    return Array.isArray(values) && values.includes(name);
  }

  static initialize(result: unknown): Features {
    return new Features(record(record(record(record(result).capabilities).experimental).vlie));
  }
}

export interface Inspection {
  version: string;
  protocol: unknown;
  features: Features;
  daemon: "local" | "none" | "remote" | "unknown";
}

const VERSION =
  /^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;

export function inspect(output: string | undefined): Inspection | undefined {
  try {
    const value = record(JSON.parse(output ?? ""));
    if (value.name !== "vlie" || typeof value.version !== "string" || !VERSION.test(value.version))
      return undefined;
    const features = new Features(value.editor_features);
    const protocol = value.editor_protocol === features.protocol ? features.protocol : undefined;
    const daemon = value.daemon_state;
    return {
      version: value.version,
      protocol,
      features,
      daemon: daemon === "local" || daemon === "none" || daemon === "remote" ? daemon : "unknown",
    };
  } catch {
    return undefined;
  }
}

export function serverDescription(
  version: string,
  source: string,
  daemon: Inspection["daemon"],
  address?: string,
): string {
  return `Vlie ${version} (${source}), ${address ? `remote daemon at ${address}` : daemon === "remote" ? "remote daemon" : daemon === "local" ? "shared daemon" : daemon === "none" ? "local daemon" : "daemon status unknown"}`;
}

/** Retain only advertised settings, including nested settings sections. */
export function advertisedSettings(
  value: unknown,
  features: Features,
  prefix = "vlie",
): Record<string, unknown> {
  const result: Record<string, unknown> = {};
  for (const [name, setting] of Object.entries(record(value))) {
    const key = `${prefix}.${name}`;
    if (features.has("settings", key)) result[name] = setting;
    else if (typeof setting === "object" && setting !== null && !Array.isArray(setting)) {
      const nested = advertisedSettings(setting, features, key);
      if (Object.keys(nested).length) result[name] = nested;
    }
  }
  return result;
}

/** An explicit editor address overrides the inherited address; blanks are absent. */
export function daemonAddress(
  setting: unknown,
  inheritedAddress?: string,
  inheritedAddr?: string,
): string | undefined {
  const configured = typeof setting === "string" ? setting.trim() : "";
  if (configured) return configured;
  const inherited = inheritedAddress !== undefined ? inheritedAddress : inheritedAddr;
  return inherited?.trim() || undefined;
}

/** Remove custom execute-command registrations the server did not negotiate. */
export function filterCommands(result: unknown, features: Features): void {
  const provider = record(record(record(result).capabilities).executeCommandProvider);
  if (Array.isArray(provider.commands)) {
    provider.commands = (provider.commands as unknown[]).filter(
      (command) =>
        typeof command === "string" &&
        (!command.startsWith("vlie.") ||
          (compatible(features.protocol) && features.has("commands", command))),
    );
  }
}
