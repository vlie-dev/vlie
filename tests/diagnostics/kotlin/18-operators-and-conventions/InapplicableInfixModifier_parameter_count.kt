// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

infix fun Int.foo(a: Int, b: Int): Int = a //~ K18004 parameter-count
infix fun Int.more(a: Int, b: Int = 1): Int = a //~ K18004 parameter-count

class C {
    infix fun bar(): Int = 1 //~ K18004 parameter-count
}
