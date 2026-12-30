//! tests: K18001 library-collection
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun collect(items: MutableList<Int>, names: MutableMap<String, Int>) {
    items += 1
    items -= listOf(1)
    names += "a" to 1
}
