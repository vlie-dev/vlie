//! tests: K01001 declaration-after-fault
fun g(a: Int) {}
fun f() {
    g(1
//~^ K01001 call-arguments
}

fun after() { val x: Int = "" }
//~^ K08001
