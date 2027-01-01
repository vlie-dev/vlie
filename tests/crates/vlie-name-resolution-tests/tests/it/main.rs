// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The name resolution integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `scope_lookup` stays its own
//! binary, because it reads process-wide work counters.

use vlie_test_support as _;
use vlie_extension_declarations as _;
use vlie_declarations_kotlin as _;

mod body_hierarchy;
mod classpath_supertypes;
mod common;
mod hierarchy;
mod implicit_supertypes;
mod internal_names;
mod member_closure_erasure;
mod name_lookup;
mod override_visibility;
mod patched_classes;
mod source_callables;
mod supertypes;
mod type_aliases;
mod type_aliases_bounds;
mod type_aliases_coverage;
mod value_class_abi;

mod constant_intrinsics;
mod statement_work;
