//! tests: K18001 unknown-operand
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Counter {
    operator fun plusAssign(n: Int): Int = n //~ K18002 assignment-result
}

fun count(m: Missing) { //~ K06001 unresolved-type-in-param-and-return
    m += 1
}
