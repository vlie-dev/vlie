// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Validates editing-rules.json against schema/editing-rules.schema.json.
import Ajv2020 from "ajv/dist/2020.js";

import { Report, readJson } from "./lib.mjs";

const report = new Report("check-editing-rules");
const schema = await readJson("schema/editing-rules.schema.json");
const rules = await readJson("editing-rules.json");

const ajv = new Ajv2020({ allErrors: true, strict: true });
const validate = ajv.compile(schema);

if (!validate(rules)) {
  for (const error of validate.errors) {
    report.fail(`editing-rules.json${error.instancePath || "/"}: ${error.message}`);
  }
}

report.finish(
  `editing-rules.json validates against the schema for ${Object.keys(rules.languages ?? {}).join(" and ")}`,
);
