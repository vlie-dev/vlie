// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for subtyping, assignability, LUB/GLB, castability, SAM, inline arguments, and member parameters.

use vlie_test_support as _;

mod castability;
mod functional;
mod inline_argument;
mod member_parameters;
mod override_return;
mod subtype_checker;
mod subtype_functions_ilt_prims;
mod subtype_lub_glb;
mod type_tests;
