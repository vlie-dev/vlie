// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-sync environment, scheduling, capture and nested-build contracts.

mod capture_collect;
mod capture_exchange;
mod capture_kit;
mod environment;
mod fingerprint;
mod flight;
mod nested;
mod nested_merge;
mod nested_paths;
mod process;
mod run;
mod template;
mod tool;
mod wire;
mod wire_graph;
mod wire_pom;
