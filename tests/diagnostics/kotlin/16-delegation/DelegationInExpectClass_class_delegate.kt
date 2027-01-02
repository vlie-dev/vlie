//! tests: K16001 in-expect-class
//! tests: K16005 class-delegate
//! verdict: kotlinc 2.5.0 reject h=4bc17c6457de8251 NOT_A_MULTIPLATFORM_COMPILATION@8:1 DELEGATION_NOT_TO_INTERFACE@8:24 IMPLEMENTATION_BY_DELEGATION_IN_EXPECT_CLASS@8:24
open class Base

val base = Base()

expect class Derived : Base by base
//~^ K16001 in-expect-class
//~^^ K16005 class-delegate
