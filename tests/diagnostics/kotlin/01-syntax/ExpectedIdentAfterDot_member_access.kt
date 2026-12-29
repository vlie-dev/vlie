//! tests: K01061 declaration-after-fault
fun f(a: String) {
    a.
//~^ K01061 member-access
}

fun after() { val x: Int = "" }
//~^ K08001
