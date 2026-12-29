//! tests: K01013 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=8ed4d66473456cc5 SYNTAX@3:6 INITIALIZER_TYPE_MISMATCH@6:26
class {}
//~^ K01013 class

fun after() { val x: Int = "" }
//~^ K08001
