// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun nested(n: Int) {
    val o = object {
        fun inObject(v: Int) = when (val x = v) { 1 -> x else -> 0 }
        val property = when (val y = n) { 1 -> y else -> 0 }
        val computed get() = when (val z = n) { 1 -> z else -> 0 }
        fun outside() = y //~ K06004
    }
    class Local {
        fun inLocal(v: Int) = when (val x = v) { 1 -> x else -> 0 }
    }
    run {
        object {
            fun inLambda(v: Int) = when (val x = v) { 1 -> x else -> 0 }
        }
    }
}
