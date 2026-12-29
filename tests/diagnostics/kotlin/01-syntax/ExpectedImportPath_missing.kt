//! tests: K01016 declaration-after-fault
import
//~^ K01016 missing

fun after() { val x: Int = "" }
//~^ K08001
