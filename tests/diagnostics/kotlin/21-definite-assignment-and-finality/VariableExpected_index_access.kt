//! tests: K21003 index-access
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun write(a: IntArray, m: MutableMap<String, Int>) {
    a[0] = 1
    a[0] += 1
    a[0]++
    m["k"] = 2
}
