//! verdict: kotlinc 2.5.0 reject h=9665abbfb2a6c529 ARGUMENT_TYPE_MISMATCH@13:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun checkedKey(key: String): String = key

fun valid(map: MutableMap<String, String>, key: String?) {
    map[checkedKey(key!!)] = key
    map[checkedKey(key)] = key!!
}

fun invalid(map: MutableMap<String, String>, key: String?) {
    map[checkedKey(key)] = key!! //~ K11003 argument-type-mismatch
    map[checkedKey(key!!)] = key
}
