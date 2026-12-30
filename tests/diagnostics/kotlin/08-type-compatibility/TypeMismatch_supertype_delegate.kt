// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Mismatched : List<Int> by listOf("") //~ K08001 supertype-delegate
val literal = object : List<Int> by listOf("") {} //~ K08001 supertype-delegate
class Other(names: List<String>) : Comparable<String> by names //~ K08001 supertype-delegate
class Fitting(numbers: MutableList<Int>) : Collection<Number> by numbers
