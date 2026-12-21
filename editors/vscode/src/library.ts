// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/**
 * The URI the client sends the server for a document. VS Code prints a
 * `vlie-lib:///<archive>/<path>` URI, whose authority is empty, as
 * `vlie-lib:/<archive>/<path>`, and the server takes only the form vlie SPC
 * 0880 states, so the empty authority goes back in (BUG-0860).
 */
export function protocolUri(text: string): string {
  return text.startsWith("vlie-lib:/") && !text.startsWith("vlie-lib://")
    ? `vlie-lib://${text.slice("vlie-lib:".length)}`
    : text;
}
