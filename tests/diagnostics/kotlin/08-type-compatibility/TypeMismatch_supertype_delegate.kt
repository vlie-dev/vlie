//! verdict: kotlinc 2.4.20 reject h=655cfe798d22370f TYPE_MISMATCH@4:33 TYPE_MISMATCH@5:37 TYPE_MISMATCH@6:58
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Mismatched : List<Int> by listOf("") //~ K08001 supertype-delegate
val literal = object : List<Int> by listOf("") {} //~ K08001 supertype-delegate
class Other(names: List<String>) : Comparable<String> by names //~ K08001 supertype-delegate
class Fitting(numbers: MutableList<Int>) : Collection<Number> by numbers
