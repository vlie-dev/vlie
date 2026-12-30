// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class C {
    operator fun compareTo(o: C): Boolean = true //~ K18002 compare-to-result
}

fun compare(a: C, b: C) {
    a < b //~ K18003 member
    a >= b //~ K18003 member
}
