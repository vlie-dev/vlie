//! tests: K01006 declaration-after-fault
fun f() {
    try {} finally 1
//~^ K01006 finally-block
}

fun after() { val x: Int = "" }
//~^ K08001
