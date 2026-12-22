// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { defineConfig } from "vitest/config";

export default defineConfig({
  // The packaging tests share the extension's `server/` directory.
  test: { include: ["test/*.test.ts"], fileParallelism: false },
});
