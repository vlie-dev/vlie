//! tests: K18004 member-or-extension
//! tests: K18004 default-value
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class C {
    infix fun to2(x: Int): Int = x
    companion object {
        infix fun of(x: Int): Int = x
    }
}
enum class E {
    A {
        infix fun entry(x: Int): Int = x
    }
}
val anonymous = object {
    infix fun member(x: Int): Int = x
}
infix fun Int.plus2(x: Int): Int = this + x
infix fun Int.withDefault(x: Int = 1): Int = this + x
