//! tests: K01015 declaration-after-fault
package
//~^ K01015 missing

fun after() { val x: Int = "" }
//~^ K08001
