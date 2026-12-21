// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/** One debug view: its command, the request it sends and the context key that offers it. */
export interface DebugView {
  command: string;
  request: string;
  contextKey: string;
  /** Whether the request takes the active document. */
  document: boolean;
}

/** The three debug views SPC-0880 lets a plugin offer (REQ-0925). */
export const DEBUG_VIEWS: DebugView[] = [
  {
    command: "vlie.showSyntaxTree",
    request: "vlie/syntaxTree",
    contextKey: "vlie.request.syntaxTree",
    document: true,
  },
  {
    command: "vlie.showItemTree",
    request: "vlie/itemTree",
    contextKey: "vlie.request.itemTree",
    document: true,
  },
  {
    command: "vlie.showMetrics",
    request: "vlie/metrics",
    contextKey: "vlie.request.metrics",
    document: false,
  },
];

/** The requests the server lists under `capabilities.experimental.vlie.requests`. */
export function advertisedRequests(result: unknown): Set<string> {
  const requests = (
    result as { capabilities?: { experimental?: { vlie?: { requests?: unknown } } } } | undefined
  )?.capabilities?.experimental?.vlie?.requests;
  return new Set(
    Array.isArray(requests) ? requests.filter((r): r is string => typeof r === "string") : [],
  );
}

/** A debug view's text: a tree exactly as the server wrote it, the metrics as indented JSON. */
export function debugText(request: string, answer: unknown): string {
  return request === "vlie/metrics" ? JSON.stringify(answer, null, 2) : String(answer);
}

/** The message for a tree request the server answered `null` (REQ-0933). */
export function unknownDocumentMessage(fileName: string): string {
  return `The Vlie server doesn't hold ${fileName}, so it has no tree for it.`;
}
