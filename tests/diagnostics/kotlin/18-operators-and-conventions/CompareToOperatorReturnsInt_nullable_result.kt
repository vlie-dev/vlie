// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class N {
    operator fun compareTo(o: N): Int? = 0 //~ K18002 compare-to-result
}
class T {
    operator fun compareTo(o: T): Nothing = TODO() //~ K18002 compare-to-result
}

fun compare(n: N, t: T) {
    n <= n //~ K18003 nullable-result
    t < t //~ K18003 nothing-result
}
