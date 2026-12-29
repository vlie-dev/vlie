//! tests: K01062 declaration-after-fault
fun f(a: String?) {
    a?.
//~^ K01062 member-access
}

fun after() { val x: Int = "" }
//~^ K08001
