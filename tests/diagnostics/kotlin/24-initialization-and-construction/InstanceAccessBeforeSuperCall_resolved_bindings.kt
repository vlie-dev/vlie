//! tests: K24005 implicit-parameter-binding
//! tests: K24005 local-constructor-binding
//! verdict: kotlinc 2.5.0 reject h=a62a1d4c6bc311dc INSTANCE_ACCESS_BEFORE_SUPER_CALL@12:33
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

open class IntFunction(f: (Int) -> Int)
open class NoArgFunction(f: () -> Int)
open class ValueBase(value: Any)

class Bound : IntFunction({ it }) { val it = 1 }
class Unbound : NoArgFunction({ it }) { val it = 1 } //~ K24005 implicit-parameter-binding

fun constructorBinding() {
    class Foo
    class Local : ValueBase(Foo()) { fun Foo() = 1 }
}
