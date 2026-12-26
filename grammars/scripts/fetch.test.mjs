// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { createServer } from "node:http";
import { test } from "node:test";

import { fetchText } from "./fetch.mjs";

/** Serves `statuses` in turn, the last one repeated, and counts requests. */
async function serve(t, statuses) {
  const seen = { requests: 0 };
  const server = createServer((_request, response) => {
    const status = statuses[Math.min(seen.requests, statuses.length - 1)];
    seen.requests += 1;
    response.writeHead(status, { connection: "close" }).end("body");
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => server.close());
  return [`http://127.0.0.1:${server.address().port}/`, seen];
}

test("a server that is briefly down is tried again", async (t) => {
  const [url, seen] = await serve(t, [503, 429, 200]);
  assert.equal(await fetchText(url, [0, 0]), "body");
  assert.equal(seen.requests, 3);
});

test("the last answer is reported once the attempts run out", async (t) => {
  const [url, seen] = await serve(t, [503]);
  await assert.rejects(fetchText(url, [0, 0]), /answered 503/);
  assert.equal(seen.requests, 3);
});

test("a missing file is not tried again", async (t) => {
  const [url, seen] = await serve(t, [404]);
  await assert.rejects(fetchText(url, [0, 0]), /answered 404/);
  assert.equal(seen.requests, 1);
});
