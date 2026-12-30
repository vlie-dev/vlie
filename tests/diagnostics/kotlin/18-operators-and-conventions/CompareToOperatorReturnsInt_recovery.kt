// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class C {
    operator fun compareTo(o: C): String = "" //~ K18002 compare-to-result
}

fun compare(a: C, b: C) {
    val smaller: Boolean = a < b //~ K18003 recovery
    val s: String = 1 //~ K08001 initializer-type
}
