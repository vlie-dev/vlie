// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for import and name resolution (ADR-0406).

vlie_runtime::work_counters! {
    NONLOCAL_LOOKUPS (Resolution) => "nonlocal_lookups", "Names checked against receivers, enclosing classes and imports.";
    IMPORT_MAPS (Resolution) => "import_maps", "Executions of the file import-map query.";
    NAMES_RESOLVED (Resolution) => "names_resolved", "Simple names looked up in a body's scopes.";
    PATHS_RESOLVED (Resolution) => "paths_resolved", "Qualified paths resolved in a body.";
    SCOPES_ENUMERATED (Resolution) => "scopes_enumerated", "Executions of the visible-names query for one scope.";
}
