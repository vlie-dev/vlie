// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod apply;
mod apply_placement;
mod baseline;
mod changes;
mod classpath;
mod config;
mod dedup;
mod discovery;
mod freshness;
mod generated;
#[cfg(unix)]
mod generator;
mod interner;
mod layout;
mod lint_listing;
mod model;
mod model_completeness;
mod model_resolution;
mod placement;
mod support;
mod versions;
mod working_set;
