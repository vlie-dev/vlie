//! tests: K21001 property-hidden-by-local
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// The name in `copy` is the local around the class, not its later property.
fun outer(): Int {
    val size = 1
    class Box {
        val copy = size
        val size = 2
    }
    return Box().copy
}
