//! tests: K07004 classifier-binding
//! verdict: kotlinc 2.5.0 reject h=313788908dae78bc INACCESSIBLE_OUTER_CLASS_RECEIVER@36:29 INACCESSIBLE_OUTER_CLASS_RECEIVER@40:27 INACCESSIBLE_OUTER_CLASS_RECEIVER@41:29
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

object Shared

open class Base {
    object Inherited
    class Made
}

class Outer {
    val Shared = 1
    val Inherited = 1
    val own = 1

    fun Made() = 1

    fun own() = 1

    fun other() = 1

    class Nested : Base() {
        object own

        class other

        fun read(): Any = own
        fun inherited(): Any = Inherited
        fun top(): Any = Shared
        fun constructed(): Any = Made()
        fun nested(): Any = other()

        // An object has no constructor, so a call passes it by.
        fun called(): Any = own() //~ K07004
    }

    class Beside {
        fun read(): Any = own //~ K07004
        fun called(): Any = other() //~ K07004
    }
}
