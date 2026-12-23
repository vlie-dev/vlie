// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { PLATFORMS, archivePlatform } from "./release-assets.ts";

// One line per extension target: `<target> <server archive platform>`. The
// release workflow reads this to pair each VSIX with the server archive it
// bundles.
for (const platform of PLATFORMS) {
  console.log(`${platform} ${archivePlatform(platform)}`);
}
