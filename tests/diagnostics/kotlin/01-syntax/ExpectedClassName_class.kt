//! tests: K01013 declaration-after-fault
class {}
//~^ K01013 class

fun after() { val x: Int = "" }
//~^ K08001
