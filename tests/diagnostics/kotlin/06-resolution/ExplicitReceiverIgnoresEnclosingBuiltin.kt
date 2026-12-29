//! workspace-classpath: no-stdlib
//! compilation: J33062
//! verdict: kotlinc 2.4.20 reject h=457dd9bad19d65cf INITIALIZER_TYPE_MISMATCH@10:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun ((Int) -> Int)?.toString(): Int = 1
class Holder {
    fun use(input: ((Int) -> Int)?): Int = input.toString()
    fun check(input: ((Int) -> Int)?) {
        val wrong: Boolean = input.toString() //~ K08001
    }
}
