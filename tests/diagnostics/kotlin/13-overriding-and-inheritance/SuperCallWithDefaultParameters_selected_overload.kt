//! tests: K13012 selected-overload
//! verdict: kotlinc 2.5.0 reject h=d584b980e0a47fa2 SUPER_CALL_WITH_DEFAULT_PARAMETERS@13:15
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

open class Base {
    open fun f(a: String) {}
    open fun f(a: Int, b: Int = 1) {}
}

class Derived : Base() {
    fun calls() {
        super.f(1) //~ K13012 selected-overload
        super.f("text")
        super.f(1, 2)
    }
}
