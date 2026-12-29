//! tests: K01014 declaration-after-fault
typealias = Int
//~^ K01014 missing

fun after() { val x: Int = "" }
//~^ K08001
