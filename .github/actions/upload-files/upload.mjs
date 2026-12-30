// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { readdir } from "node:fs/promises";
import { join } from "node:path";
import { ArtifactNotFoundError, DefaultArtifactClient } from "@actions/artifact";

/** Uploads each file of `directory` for the later jobs of the run. */
export default async function upload(directory) {
  const client = new DefaultArtifactClient();
  for (const file of (await readdir(directory)).sort()) {
    const name = file.split(".")[0];
    // A rerun publishes the build of this attempt under the same name.
    if (Number(process.env.GITHUB_RUN_ATTEMPT) > 1) {
      try {
        await client.deleteArtifact(name);
      } catch (error) {
        if (!(error instanceof ArtifactNotFoundError)) throw error;
      }
    }
    // The files are compressed already.
    const options = { compressionLevel: 0, retentionDays: 1 };
    const { id, size } = await client.uploadArtifact(name, [join(directory, file)], directory, options);
    if (!id) {
      throw new Error(`${file} wasn't uploaded`);
    }
    console.log(`${name}: ${size} bytes`);
  }
}
