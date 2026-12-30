//! tests: K18003 unknown-operand
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class C {
    operator fun compareTo(o: C): String = "" //~ K18002 compare-to-result
}

fun compare(c: C) {
    missing() < c //~ K06004 unresolved-callee-in-expression
}
