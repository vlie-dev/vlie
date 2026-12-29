//! tests: K01005 declaration-after-fault
val f: (a: Int) = TODO()
//~^ K01005 named-function-type

fun after() { val x: Int = "" }
//~^ K08001
