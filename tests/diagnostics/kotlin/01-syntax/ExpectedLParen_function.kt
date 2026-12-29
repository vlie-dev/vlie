//! tests: K01007 declaration-after-fault
fun f { }
//~^ K01007 function

fun after() { val x: Int = "" }
//~^ K08001
