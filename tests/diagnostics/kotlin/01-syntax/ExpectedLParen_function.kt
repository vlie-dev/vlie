//! tests: K01007 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=dbe2e5317278e1c8 SYNTAX@3:6 INITIALIZER_TYPE_MISMATCH@6:26
fun f { }
//~^ K01007 function

fun after() { val x: Int = "" }
//~^ K08001
