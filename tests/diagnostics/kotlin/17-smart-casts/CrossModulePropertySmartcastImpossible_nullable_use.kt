//! tests: K17007 nullable-use
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun read(pair: Pair<String?, Int>): String? {
    if (pair.first != null) {
        val copy: String? = pair.first
        println("${pair.first} $copy ${pair.first?.length}")
        return pair.first
    }
    return null
}
