// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated Java declaration diagnostic checks.

use vlie_test_support as _;

mod checked;
mod class_kind;
mod class_kind_sealed;
mod construction;
mod context;
mod context_enclosing;
mod exceptions;
mod generics;
mod generics_bounds;
mod java_bound_graph;
mod java_redeclaration;
mod redeclaration_members;
mod resolution;
mod serial;
mod serial_hooks;
mod serial_superclass_chain;
mod support;
mod unused_imports;
mod version_context;
