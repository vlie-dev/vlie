//! tests: K01008 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=8484266e6f3ee8ea SYNTAX@3:10 INITIALIZER_TYPE_MISMATCH@6:26
class A<T {}
//~^ K01008 type-parameters

fun after() { val x: Int = "" }
//~^ K08001
