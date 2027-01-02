// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Kotlin construction, inheritance, override, and class-kind check tests.

use vlie_test_support as _;

mod case;
mod constructor_delegation;
mod constructor_delegation_to_primary;
mod data_class_members;
mod edits_and_versions;
mod expansive_inheritance;
mod fun_interface_members;
mod inheritance_cycles;
mod inherited_conflicts;
mod inherited_members;
mod instance_access;
mod interface_delegation;
mod library_supertypes;
mod override_defaults;
mod override_rules;
mod override_signatures;
mod sealed_supertypes;
mod super_calls;
mod supertype_list;
mod value_class_recursion;
