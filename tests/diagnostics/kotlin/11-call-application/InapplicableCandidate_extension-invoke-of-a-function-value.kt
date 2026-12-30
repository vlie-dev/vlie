//! tests: K11003 extension-invoke-of-a-function-value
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
