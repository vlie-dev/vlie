//! tests: K18003 int-result
//! tests: K18003 explicit-call
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

typealias Sign = Int

class C {
    operator fun compareTo(o: C): Sign = 0
}
class D {
    operator fun compareTo(o: D) = 0
}
class E {
    operator fun compareTo(o: E): String = "" //~ K18002 compare-to-result
}

fun compare(c: C, d: D, e: E) {
    c < c
    d > d
    e.compareTo(e)
}
