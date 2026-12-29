//! tests: K01014 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=b8214e3c7b1b1bca SYNTAX@3:10 INITIALIZER_TYPE_MISMATCH@6:26
typealias = Int
//~^ K01014 missing

fun after() { val x: Int = "" }
//~^ K08001
