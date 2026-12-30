//! tests: K11003 extension-invoke-of-a-function-value
//! verdict: kotlinc 2.5.0 reject h=cb300c9c5ebcde75 ARGUMENT_TYPE_MISMATCH@12:18 ARGUMENT_TYPE_MISMATCH@18:18 ARGUMENT_TYPE_MISMATCH@19:18 ARGUMENT_TYPE_MISMATCH@25:18 ARGUMENT_TYPE_MISMATCH@26:18 NONE_APPLICABLE@27:11
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Tag

operator fun (() -> Int).invoke(tag: Tag): String = "t"

fun use(plain: () -> Int) {
    val text: String = plain.invoke(Tag())
    plain.invoke(1) //~ K11003
}

fun local(plain: (String) -> Int) {
    fun ((String) -> Int).invoke(tag: Tag, n: Int): Int = n
    plain.invoke(Tag(), 1)
    plain.invoke("", 1) //~ K11003
    plain.invoke(1) //~ K11003
}

fun nested(plain: () -> Int) {
    fun (() -> Int).invoke(tag: Tag, n: Int): Int = n
    val text: String = plain.invoke(Tag())
    plain.invoke(1) //~ K11003
    plain.invoke(1, 2) //~ K11003
    plain.invoke(1, 2, 3) //~ K11002
}
