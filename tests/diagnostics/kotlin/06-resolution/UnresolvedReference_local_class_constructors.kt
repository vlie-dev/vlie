//! tests: K06004 local-class-constructors
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=ddafb7998cfeeb50
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun foo() {
    class Foo
    Foo()

    class WithArgument(val value: Int)
    WithArgument(1)

    if (true) {
        Foo()
        class Nested(val value: Int)
        Nested(2)
    }
}
