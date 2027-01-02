// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure Java and Kotlin constant value evaluation and intrinsics.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A constant is assigned to another type only where its value fits or the type widens. | pure data structure or algorithm | — | `tests/crates/vlie-constant-evaluation-tests/tests/it/java_conversions.rs::a_small_constant_is_assigned_where_the_jls_allows_it` |
//! | An `int` literal keeps its low 32 bits. | pure data structure or algorithm | — | `tests/crates/vlie-constant-evaluation-tests/tests/it/java_conversions.rs::an_int_literal_keeps_its_low_32_bits` |
//! | Only integer literals and operators on them take their type from the context. | pure data structure or algorithm | — | `tests/crates/vlie-constant-evaluation-tests/tests/it/kotlin_literals.rs::a_part_that_has_a_type_of_its_own_fixes_the_type` |
//! | A chain of literals of any length is walked without recursion. | pure data structure or algorithm | — | `tests/crates/vlie-constant-evaluation-tests/tests/it/kotlin_literals.rs::a_long_chain_of_literals_is_walked_without_recursion` |
//! | Whitespace is what the JDK calls whitespace or a space character, for every UTF-16 unit. | pure data structure or algorithm | — | `tests/crates/vlie-constant-evaluation-tests/tests/it/kotlin_strings.rs::whitespace_is_what_the_jdk_calls_whitespace_or_a_space_character` |
//! | Trimming and case mapping keep a lone surrogate and read the text around it as words. | pure data structure or algorithm | — | `tests/crates/vlie-constant-evaluation-tests/tests/it/kotlin_strings.rs::a_lone_surrogate_ends_a_word_for_the_final_sigma` |
//! | A string too long to keep has no computed value. | pure data structure or algorithm | — | `tests/crates/vlie-constant-evaluation-tests/tests/it/kotlin_strings.rs::a_string_too_long_to_keep_has_no_computed_value` |
//! | Floating values compare in the total order of the JVM. | pure data structure or algorithm | — | `tests/crates/vlie-constant-evaluation-tests/tests/it/kotlin_numbers.rs::floating_values_compare_in_the_total_order_of_the_jvm` |
//! | Integer division wraps at the smallest value and has no result for zero. | pure data structure or algorithm | — | `tests/crates/vlie-constant-evaluation-tests/tests/it/kotlin_numbers.rs::floor_div_rounds_toward_negative_infinity` |

pub mod java_conversions;
pub mod kotlin_intrinsics;
pub mod kotlin_literals;
