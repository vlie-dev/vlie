//! tests: K01010 declaration-after-fault
class A(val a: )
//~^ K01010 class-parameter

fun after() { val x: Int = "" }
//~^ K08001
