// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/** The server's request for one value a refactoring needs from the user. */
export const INPUT_REQUEST = "vlie/inputRequest";

export interface InputParams {
  /** The title of the action the value is for. */
  title: string;
  key: string;
  label: string;
  kind: "text" | "typeName" | "packageName" | "className";
  default?: string;
}

/** Declare that this client answers {@link INPUT_REQUEST}. */
export function declareInput(capabilities: { experimental?: unknown }): void {
  capabilities.experimental = {
    ...(capabilities.experimental as object | undefined),
    vlieInputRequest: true,
  };
}

/** How the input box asks for the value. It stays open while the user reads the code. */
export function inputBox(params: InputParams): {
  title: string;
  prompt: string;
  value: string;
  ignoreFocusOut: boolean;
} {
  return {
    title: params.title,
    prompt: params.label,
    value: params.default ?? "",
    ignoreFocusOut: true,
  };
}
