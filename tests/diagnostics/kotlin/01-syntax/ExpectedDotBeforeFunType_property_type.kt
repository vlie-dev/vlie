//! tests: K01060 declaration-after-fault
val f: Int () -> Unit = {}
//~^ K01060 property-type

fun after() { val x: Int = "" }
//~^ K08001
