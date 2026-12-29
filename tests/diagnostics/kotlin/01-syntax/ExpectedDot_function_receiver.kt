//! tests: K01004 declaration-after-fault
fun (Int) twice() = 1
//~^ K01004 function-receiver

fun after() { val x: Int = "" }
//~^ K08001
