//! tests: K01016 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=e4a69cfa29b2d0e2 SYNTAX@3:7 INITIALIZER_TYPE_MISMATCH@6:26
import
//~^ K01016 missing

fun after() { val x: Int = "" }
//~^ K08001
