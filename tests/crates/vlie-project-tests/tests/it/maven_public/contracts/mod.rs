// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven effective model, dependency recovery, and lifecycle contracts.

mod ant;
mod build;
mod compilations;
mod compiler;
mod effective;
mod extras;
#[cfg(unix)]
mod freshness;
mod generated;
mod lifecycle;
mod pom;
mod pom_models;
#[cfg(unix)]
mod processor_availability;
mod reactor;
mod recovery;
mod toolchain;
mod tree;
mod unpacked;
mod version;
