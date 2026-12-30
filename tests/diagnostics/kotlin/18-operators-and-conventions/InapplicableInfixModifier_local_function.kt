// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun outer() {
    infix fun local(x: Int): Int = x //~ K18004 local-function
    val block = {
        infix fun inLambda(x: Int): Int = x //~ K18004 local-function
    }
}
